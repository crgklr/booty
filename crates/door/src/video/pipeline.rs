//! The thread that owns the GStreamer pipeline.

use super::{Clip, Playlist, Shared, Slot, Waiting};
use anyhow::{Context, anyhow};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app::{AppSink, AppSinkCallbacks};
use gstreamer_video as gst_video;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc},
    thread,
    time::{Duration, Instant},
};

/// A hardware decoder that has shown nothing by now never will.
const PATIENCE: Duration = Duration::from_secs(3);
/// Nor will one that stops for this long in the middle of a clip go on. Pictures come thirty times a second.
const STALL: Duration = Duration::from_secs(2);

pub enum Order {
    Play(Playlist),
    Stop,
    /// A message from the pipeline with this number. Pipelines already replaced are ignored.
    Heard(u64, gst::Message),
}

pub struct Worker {
    shared: Option<Shared>,
    slot: Slot,
    new_frame: Arc<dyn Fn() + Send + Sync>,
    orders: mpsc::Sender<Order>,
    /// Set after the hardware decoder fails once, so a bad one is not tried for every clip.
    software: bool,
    playing: Option<Playing>,
    count: u64,
}

struct Playing {
    pipeline: gst::Pipeline,
    playlist: Playlist,
    at: usize,
    /// When the last picture came, or the clip began. `None` when the video hardware is not used.
    alive: Option<Arc<Mutex<Instant>>>,
    started: bool,
}

impl Playing {
    /// When to give up on the hardware decoder, unless a picture comes first.
    fn deadline(&self) -> Option<Instant> {
        let last = *lock(self.alive.as_ref()?);
        Some(last + if self.started { STALL } else { PATIENCE })
    }
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Drop for Playing {
    fn drop(&mut self) {
        if let Err(e) = self.pipeline.set_state(gst::State::Null) {
            log::warn!("a clip did not stop cleanly: {e}");
        }
    }
}

impl Worker {
    pub fn start(
        shared: Option<Shared>,
        slot: Slot,
        new_frame: Arc<dyn Fn() + Send + Sync>,
    ) -> anyhow::Result<mpsc::Sender<Order>> {
        let (orders, inbox) = mpsc::channel();
        let mut worker = Self {
            shared,
            slot,
            new_frame,
            orders: orders.clone(),
            software: std::env::var("BOOTY_VIDEO").is_ok_and(|v| v == "software"),
            playing: None,
            count: 0,
        };
        thread::Builder::new().name("video".into()).spawn(move || {
            loop {
                let wait = worker.playing.as_ref().and_then(Playing::deadline);
                let order = match wait.map(|deadline| deadline.saturating_duration_since(Instant::now())) {
                    None => inbox.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
                    Some(left) => inbox.recv_timeout(left),
                };
                match order {
                    Ok(order) => worker.obey(order),
                    Err(mpsc::RecvTimeoutError::Timeout) => worker.look_after(),
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
        })?;
        Ok(orders)
    }

    fn obey(&mut self, order: Order) {
        match order {
            Order::Play(playlist) => self.begin(playlist, 0),
            Order::Stop => self.clear(),
            Order::Heard(count, message) if count == self.count => self.hear(&message),
            Order::Heard(..) => {}
        }
    }

    /// The time is up, unless pictures came meanwhile.
    fn look_after(&mut self) {
        let deadline = self.playing.as_ref().and_then(Playing::deadline);
        if deadline.is_some_and(|deadline| deadline <= Instant::now()) {
            self.give_up("the video hardware shows nothing");
        }
    }

    fn clear(&mut self) {
        self.count += 1;
        self.playing = None;
        *lock(&self.slot) = None;
    }

    fn begin(&mut self, playlist: Playlist, at: usize) {
        self.clear();
        let Some(clip) = playlist.clips.get(at).cloned() else { return };
        let alive = self.hardware().map(|_| Arc::new(Mutex::new(Instant::now())));
        let pipeline = self.build(&clip, &playlist, alive.clone()).unwrap_or_else(|e| {
            log::warn!("{e:#}");
            // Stands in for the one that could not be made, so there is one way to give up.
            gst::Pipeline::new()
        });
        // Paused first: the first picture is the one at the clip's start, and only a seek gets there.
        let failed = pipeline.children().is_empty() || pipeline.set_state(gst::State::Paused).is_err();
        self.playing = Some(Playing { pipeline, playlist, at, alive, started: false });
        if failed {
            self.give_up("it cannot be played");
        }
    }

    /// Tries the clip that is playing again without the video hardware. If that was not it, the rest of the list goes
    /// on without this clip.
    fn give_up(&mut self, why: &str) {
        let Some(playing) = &self.playing else { return };
        let (mut playlist, at) = (playing.playlist.clone(), playing.at);
        log::warn!("{}: {why}", playlist.clips[at].path.display());
        let was_hardware = self.hardware().is_some();
        if was_hardware && let Some(stuck) = self.playing.take() {
            // Stopping hardware that hangs may hang too, and must not hold up the clip.
            let stopping = thread::Builder::new().name("video stop".into()).spawn(move || drop(stuck));
            if let Err(e) = stopping {
                log::warn!("no thread to stop a clip on: {e}");
            }
        }
        self.clear();
        if was_hardware {
            log::warn!("clips are decoded by the processor from now on");
            self.software = true;
            self.begin(playlist, at);
        } else {
            playlist.clips.remove(at);
            self.begin(playlist, 0);
        }
    }

    fn hardware(&self) -> Option<&'static str> {
        if self.software { None } else { hardware_decoder() }
    }

    fn hear(&mut self, message: &gst::Message) {
        use gst::MessageView;
        let Some(playing) = &mut self.playing else { return };
        match message.view() {
            // Every seek ends in one of these too, and only the first starts the clip.
            MessageView::AsyncDone(_) if !playing.started => {
                playing.started = true;
                if let Some(alive) = &playing.alive {
                    *lock(alive) = Instant::now();
                }
                self.rewind();
                if let Some(playing) = &self.playing
                    && let Err(e) = playing.pipeline.set_state(gst::State::Playing)
                {
                    log::warn!("a clip did not start: {e}");
                }
            }
            // Not a sign of life: a decoder that lost its pictures still comes to the end.
            MessageView::Eos(_) => {
                if playing.playlist.clips.len() == 1 {
                    self.rewind();
                } else {
                    let (playlist, next) = (playing.playlist.clone(), (playing.at + 1) % playing.playlist.clips.len());
                    self.begin(playlist, next);
                }
            }
            MessageView::Error(e) => {
                self.give_up(&format!("{} ({})", e.error(), e.debug().unwrap_or_default()));
            }
            _ => {}
        }
    }

    /// Goes to the clip's start. It empties the decoder, which then has one keyframe to decode, and the last picture
    /// stays on screen meanwhile. (Segment seeks, made for loops, freeze: the decoder answers "the end" to pictures
    /// past the clip's end, and the queue before it goes on believing that.)
    fn rewind(&self) {
        let Some(playing) = &self.playing else { return };
        let clip = &playing.playlist.clips[playing.at];
        let time = |at: Duration| gst::ClockTime::try_from(at).unwrap_or_default();
        let (start, end) = (time(clip.start), time(clip.end));
        // The start is a keyframe, so landing on it exactly costs nothing.
        let flags = gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE;
        if let Err(e) = playing.pipeline.seek(1.0, flags, gst::SeekType::Set, start, gst::SeekType::Set, end) {
            log::warn!("a clip did not loop: {e}");
        }
    }

    fn build(
        &self,
        clip: &Clip,
        playlist: &Playlist,
        alive: Option<Arc<Mutex<Instant>>>,
    ) -> anyhow::Result<gst::Pipeline> {
        let decoder = match self.hardware() {
            Some(decoder) => decoder.to_owned(),
            // Two threads: enough for these clips, and the drawing thread keeps cores of its own.
            None => "avdec_h264 max-threads=2".to_owned(),
        };
        let tail = match &self.shared {
            Some(_) => "glsinkbin name=screen".to_owned(),
            None => format!(
                "queue max-size-buffers=2 ! videoconvertscale n-threads=2 ! video/x-raw,format=RGBA,pixel-aspect-ratio=1/1,width=[1,{}],height=[1,{}] \
                 ! appsink name=frames",
                playlist.width.max(1),
                playlist.height.max(1)
            ),
        };
        // Only the picture is taken out of the file. The sound is never decoded.
        let text = format!("filesrc name=file ! qtdemux name=d d.video_0 ! queue ! h264parse ! {decoder} ! {tail}");
        let pipeline = gst::parse::launch(&text)?.downcast::<gst::Pipeline>().map_err(|_| anyhow!("not a pipeline"))?;
        pipeline.by_name("file").context("no file source")?.set_property("location", &clip.path);
        let frames = match &self.shared {
            Some(_) => {
                let caps = gst_video::VideoCapsBuilder::new()
                    .features([gstreamer_gl::CAPS_FEATURE_MEMORY_GL_MEMORY])
                    .format(gst_video::VideoFormat::Rgba)
                    .field("texture-target", "2D")
                    .build();
                let frames = AppSink::builder().caps(&caps).build();
                pipeline.by_name("screen").context("no screen sink")?.set_property("sink", &frames);
                frames
            }
            None => {
                let sink = pipeline.by_name("frames").context("no frame sink")?;
                sink.downcast::<AppSink>().map_err(|_| anyhow!("not a frame sink"))?
            }
        };
        frames.set_max_buffers(1);
        frames.set_drop(true);
        self.deliver(&frames, clip.path.clone(), alive);
        #[cfg(feature = "dev")]
        crate::dev::stall_decoder(&pipeline);
        self.listen(&pipeline)?;
        Ok(pipeline)
    }

    /// Puts each new frame in the slot.
    fn deliver(&self, frames: &AppSink, clip: PathBuf, alive: Option<Arc<Mutex<Instant>>>) {
        let (slot, new_frame, shared) = (self.slot.clone(), self.new_frame.clone(), self.shared.clone());
        let take = move |sample: gst::Sample| {
            if let Some(alive) = &alive {
                *lock(alive) = Instant::now();
            }
            let waiting = match &shared {
                Some(shared) => shared.frame(&sample).map(Waiting::Texture),
                None => pixels(&sample).map(Waiting::Pixels),
            };
            if let Some(waiting) = waiting {
                *lock(&slot) = Some((clip.clone(), waiting));
                new_frame();
            }
            Ok(gst::FlowSuccess::Ok)
        };
        frames.set_callbacks(
            AppSinkCallbacks::builder()
                .new_sample(move |sink| take(sink.pull_sample().map_err(|_| gst::FlowError::Eos)?))
                .build(),
        );
    }

    fn listen(&self, pipeline: &gst::Pipeline) -> anyhow::Result<()> {
        let (orders, count, shared) = (self.orders.clone(), self.count, self.shared.clone());
        let bus = pipeline.bus().context("no message bus")?;
        bus.set_sync_handler(move |_, message| {
            if let Some(shared) = &shared {
                shared.answer(message);
            }
            use gst::MessageView::{AsyncDone, Eos, Error};
            if matches!(message.view(), AsyncDone(_) | Eos(_) | Error(_)) {
                let _ = orders.send(Order::Heard(count, message.clone()));
            }
            gst::BusSyncReply::Drop
        });
        Ok(())
    }
}

/// The Pi's H.264 decoder. GStreamer lists it only when the hardware is there.
fn hardware_decoder() -> Option<&'static str> {
    #[cfg(feature = "dev")]
    if let Some(broken) = crate::dev::broken_decoder() {
        return Some(broken);
    }
    gst::ElementFactory::find("v4l2h264dec").map(|_| "v4l2h264dec capture-io-mode=dmabuf")
}

fn pixels(sample: &gst::Sample) -> Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>> {
    let info = gst_video::VideoInfo::from_caps(sample.caps()?).ok()?;
    let frame = gst_video::VideoFrameRef::from_buffer_ref_readable(sample.buffer()?, &info).ok()?;
    let mut out = slint::SharedPixelBuffer::new(info.width(), info.height());
    let row = info.width() as usize * 4;
    let stride = usize::try_from(*info.stride().first()?).ok()?;
    let source = frame.plane_data(0).ok()?;
    for (to, from) in out.make_mut_bytes().chunks_exact_mut(row).zip(source.chunks(stride)) {
        to.copy_from_slice(from.get(..row)?);
    }
    Some(out)
}
