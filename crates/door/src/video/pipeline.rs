//! The thread that owns the GStreamer pipeline.

use super::{Playlist, Shared, Slot, Waiting};
use anyhow::{Context, anyhow};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app::{AppSink, AppSinkCallbacks};
use gstreamer_video as gst_video;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    thread,
};

/// ScreenScraper's clips fade in from black and out to it. Left out, or every game would blink as its clip starts.
const FADE: gst::ClockTime = gst::ClockTime::from_seconds(1);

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
            while let Ok(order) = inbox.recv() {
                worker.obey(order);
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

    fn clear(&mut self) {
        self.count += 1;
        self.playing = None;
        *self.slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn begin(&mut self, playlist: Playlist, at: usize) {
        self.clear();
        let Some(clip) = playlist.clips.get(at).cloned() else { return };
        match self.build(&clip, &playlist) {
            Ok(pipeline) => {
                // Paused first: the loop below needs a seek before the first frame is shown.
                if let Err(e) = pipeline.set_state(gst::State::Paused) {
                    log::warn!("{} cannot be played: {e}", clip.display());
                }
                self.playing = Some(Playing { pipeline, playlist, at });
            }
            Err(e) => log::warn!("{} cannot be played: {e:#}", clip.display()),
        }
    }

    fn hear(&mut self, message: &gst::Message) {
        use gst::MessageView;
        let Some(playing) = &self.playing else { return };
        match message.view() {
            MessageView::AsyncDone(_) if playing.pipeline.current_state() == gst::State::Paused => {
                // Segment seeks let a clip start again without emptying the decoder, so the loop has no gap.
                self.rewind(gst::SeekFlags::FLUSH);
                if let Some(playing) = &self.playing
                    && let Err(e) = playing.pipeline.set_state(gst::State::Playing)
                {
                    log::warn!("a clip did not start: {e}");
                }
            }
            MessageView::SegmentDone(_) | MessageView::Eos(_) => {
                if playing.playlist.clips.len() == 1 {
                    self.rewind(gst::SeekFlags::empty());
                } else {
                    let (playlist, next) = (playing.playlist.clone(), (playing.at + 1) % playing.playlist.clips.len());
                    self.begin(playlist, next);
                }
            }
            MessageView::Error(e) => {
                let clip = playing.playlist.clips[playing.at].display();
                log::warn!("{clip}: {} ({})", e.error(), e.debug().unwrap_or_default());
                let (mut playlist, at) = (playing.playlist.clone(), playing.at);
                let was_hardware = !self.software && hardware_decoder().is_some();
                self.clear();
                if was_hardware {
                    self.software = true;
                    self.begin(playlist, at);
                } else {
                    // The rest of the list goes on without it.
                    playlist.clips.remove(at);
                    self.begin(playlist, 0);
                }
            }
            _ => {}
        }
    }

    fn rewind(&self, extra: gst::SeekFlags) {
        let Some(playing) = &self.playing else { return };
        let length = playing.pipeline.query_duration::<gst::ClockTime>().unwrap_or_default();
        let (start, end) = if length > FADE * 4 { (FADE, length - FADE) } else { (gst::ClockTime::ZERO, length) };
        // Starting on a whole picture means nothing has to be decoded and thrown away first.
        let flags = gst::SeekFlags::SEGMENT | gst::SeekFlags::KEY_UNIT | gst::SeekFlags::SNAP_AFTER | extra;
        if let Err(e) = playing.pipeline.seek(1.0, flags, gst::SeekType::Set, start, gst::SeekType::Set, end) {
            log::warn!("a clip did not loop: {e}");
        }
    }

    fn build(&self, clip: &Path, playlist: &Playlist) -> anyhow::Result<gst::Pipeline> {
        let decoder = match hardware_decoder() {
            Some(name) if !self.software => format!("{name} capture-io-mode=dmabuf"),
            // Two threads: enough for these clips, and the drawing thread keeps cores of its own.
            _ => "avdec_h264 max-threads=2".to_owned(),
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
        pipeline.by_name("file").context("no file source")?.set_property("location", clip);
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
        self.deliver(&frames, clip.to_path_buf());
        self.listen(&pipeline)?;
        Ok(pipeline)
    }

    /// Puts each new frame in the slot.
    fn deliver(&self, frames: &AppSink, clip: PathBuf) {
        let (slot, new_frame, shared) = (self.slot.clone(), self.new_frame.clone(), self.shared.clone());
        let take = move |sample: gst::Sample| {
            let waiting = match &shared {
                Some(shared) => shared.frame(&sample).map(Waiting::Texture),
                None => pixels(&sample).map(Waiting::Pixels),
            };
            if let Some(waiting) = waiting {
                *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some((clip.clone(), waiting));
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
            use gst::MessageView::{AsyncDone, Eos, Error, SegmentDone};
            if matches!(message.view(), AsyncDone(_) | Eos(_) | Error(_) | SegmentDone(_)) {
                let _ = orders.send(Order::Heard(count, message.clone()));
            }
            gst::BusSyncReply::Drop
        });
        Ok(())
    }
}

/// The Pi's H.264 decoder. GStreamer lists it only when the hardware is there.
fn hardware_decoder() -> Option<&'static str> {
    const NAME: &str = "v4l2h264dec";
    gst::ElementFactory::find(NAME).map(|_| NAME)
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
