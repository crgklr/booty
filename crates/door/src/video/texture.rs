//! Frames as graphics textures, shared between GStreamer and the screen without copying them through memory.
//!
//! On a Pi the decoder's output is imported straight into the graphics chip, turned into a plain texture there,
//! and drawn. This needs both sides to use the same EGL display, which is why the context is taken from Slint.
#![allow(unsafe_code)] // Handing one library's graphics context to another cannot be expressed safely.

use anyhow::{Context, anyhow, ensure};
use gstreamer as gst;
use gstreamer_gl as gst_gl;
use gstreamer_gl::prelude::*;
use gstreamer_video as gst_video;
use std::{ffi::c_void, num::NonZeroU32};

/// The screen's graphics context as GStreamer sees it.
#[derive(Clone)]
pub struct Shared {
    context: gst_gl::GLContext,
    display: gst_gl::GLDisplay,
}

impl Shared {
    /// Call while the screen's context is current: from Slint's rendering notifier, at setup.
    pub fn from_screen(api: &slint::GraphicsAPI) -> anyhow::Result<Self> {
        let slint::GraphicsAPI::NativeOpenGL { get_proc_address } = api else {
            return Err(anyhow!("the screen is not drawn with OpenGL"));
        };
        gst::init()?;
        let address = get_proc_address(c"eglGetCurrentDisplay");
        ensure!(!address.is_null(), "the screen does not use EGL");
        // SAFETY: the EGL specification fixes this function's signature, and the pointer is not null.
        let display = unsafe {
            let current: extern "C" fn() -> *mut c_void = std::mem::transmute(address);
            current()
        };
        let platform = gst_gl::GLPlatform::EGL;
        let handle = gst_gl::GLContext::current_gl_context(platform);
        ensure!(!display.is_null() && handle != 0, "no EGL context is current");
        let (api, _, _) = gst_gl::GLContext::current_gl_api(platform);
        // SAFETY: both handles are current on this thread and belong to Slint, which outlives the player.
        let (display, context) = unsafe {
            let display = gstreamer_gl_egl::GLDisplayEGL::with_egl_display(display as usize)?;
            let context = gst_gl::GLContext::new_wrapped(&display, handle, platform, api);
            (display.upcast::<gst_gl::GLDisplay>(), context.context("GStreamer refused the screen's context")?)
        };
        context.activate(true)?;
        context.fill_info()?;
        Ok(Self { context, display })
    }

    /// Answers a pipeline element that asks which graphics context to use.
    pub fn answer(&self, message: &gst::Message) {
        let gst::MessageView::NeedContext(need) = message.view() else { return };
        let Some(element) = message.src().and_then(|s| s.downcast_ref::<gst::Element>()) else { return };
        if need.context_type() == *gst_gl::GL_DISPLAY_CONTEXT_TYPE {
            let context = gst::Context::new(&gst_gl::GL_DISPLAY_CONTEXT_TYPE, true);
            context.set_gl_display(Some(&self.display));
            element.set_context(&context);
        } else if need.context_type() == "gst.gl.app_context" {
            let mut context = gst::Context::new("gst.gl.app_context", true);
            if let Some(context) = context.get_mut() {
                context.structure_mut().set("context", &self.context);
            }
            element.set_context(&context);
        }
    }

    pub fn frame(&self, sample: &gst::Sample) -> Option<Frame> {
        let mut buffer = sample.buffer_owned()?;
        let info = gst_video::VideoInfo::from_caps(sample.caps()?).ok()?;
        // Marks the point where GStreamer finished drawing this frame, so the screen can wait for it.
        let memory = buffer.peek_memory(0).downcast_memory_ref::<gst_gl::GLBaseMemory>()?.context().clone();
        if let Some(sync) = buffer.meta::<gst_gl::GLSyncMeta>() {
            sync.set_sync_point(&memory);
        } else {
            gst_gl::GLSyncMeta::add(buffer.make_mut(), &memory).set_sync_point(&memory);
        }
        Some(Frame { buffer, info, context: self.context.clone() })
    }
}

/// One frame held in graphics memory.
pub struct Frame {
    buffer: gst::Buffer,
    info: gst_video::VideoInfo,
    context: gst_gl::GLContext,
}

impl Frame {
    /// The frame as a picture. Valid only while this `Frame` is alive.
    pub fn image(&self) -> Option<slint::Image> {
        if let Some(sync) = self.buffer.meta::<gst_gl::GLSyncMeta>() {
            sync.wait(&self.context);
        }
        let frame = gst_gl::GLVideoFrameRef::from_buffer_ref_readable(self.buffer.as_ref(), &self.info).ok()?;
        let texture = NonZeroU32::new(frame.texture_id(0).ok()?)?;
        let size = [self.info.width(), self.info.height()].into();
        // SAFETY: the texture is a plain 2D RGBA one (the pipeline's caps say so) in a context that shares with
        // Slint's, and `buffer` keeps it alive for as long as it is on screen.
        Some(unsafe { slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(texture, size) }.build())
    }
}

