//! Draws mpv video into an OpenGL texture that Slint shows as an `Image`.
//!
//! Flow:
//! 1. Slint creates its OpenGL context and calls `RenderingSetup`. We create
//!    the mpv render context there, using Slint's `get_proc_address`.
//! 2. mpv calls the update callback (on any thread) when a new frame is ready.
//!    We set a flag and ask Slint to redraw.
//! 3. In `BeforeRendering` we let mpv render into one of two textures, swap
//!    them, and hand the fresh one to the UI. Slint then draws the UI on top.
//! 4. `RenderingTeardown` frees the mpv render context while the GL context
//!    is still current.

use std::ffi::{CStr, CString, c_void};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use glow::HasContext;
use libmpv2::Mpv;
use libmpv2::render::{
    OpenGLInitParams, RenderContext, RenderParam, RenderParamApiType, mpv_render_update,
};

/// Borrowed pointer to Slint's `get_proc_address` closure.
///
/// mpv only resolves GL functions inside `mpv_render_context_create` (libmpv2
/// frees this value right after that call returns), so the pointer is only
/// used while the closure it points to is alive.
struct GlLoader(*const (dyn Fn(&CStr) -> *const c_void + 'static));

fn mpv_get_proc_address(loader: &GlLoader, name: &str) -> *mut c_void {
    let Ok(name) = CString::new(name) else {
        return std::ptr::null_mut();
    };
    // SAFETY: see `GlLoader`; only called during render context creation.
    let f = unsafe { &*loader.0 };
    f(&name) as *mut c_void
}

/// One colour texture with a framebuffer object around it.
struct Target {
    texture: glow::Texture,
    fbo: glow::Framebuffer,
    width: u32,
    height: u32,
}

impl Target {
    /// `None` (logged) when the driver can't create the texture or the
    /// framebuffer, e.g. out of video memory: the video then stays blank
    /// rather than the app aborting.
    ///
    /// # Safety
    /// The OpenGL context behind `gl` must be current on this thread.
    unsafe fn new(gl: &glow::Context, width: u32, height: u32) -> Option<Self> {
        unsafe {
            let saved_tex = gl.get_parameter_texture(glow::TEXTURE_BINDING_2D);
            let saved_fbo = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);

            let texture = match gl.create_texture() {
                Ok(t) => t,
                Err(e) => {
                    log::error!("couldn't create the video texture: {e}");
                    return None;
                }
            };
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::LINEAR as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::LINEAR as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                width as i32,
                height as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );

            let fbo = match gl.create_framebuffer() {
                Ok(f) => f,
                Err(e) => {
                    log::error!("couldn't create the video framebuffer: {e}");
                    gl.bind_texture(glow::TEXTURE_2D, saved_tex);
                    gl.delete_texture(texture);
                    return None;
                }
            };
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(texture),
                0,
            );
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            if status != glow::FRAMEBUFFER_COMPLETE {
                log::warn!("video framebuffer incomplete: 0x{status:x}");
            }
            // Start black so nothing undefined shows before the first frame.
            gl.viewport(0, 0, width as i32, height as i32);
            gl.clear_color(0.0, 0.0, 0.0, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);

            gl.bind_framebuffer(glow::FRAMEBUFFER, saved_fbo);
            gl.bind_texture(glow::TEXTURE_2D, saved_tex);

            Some(Self {
                texture,
                fbo,
                width,
                height,
            })
        }
    }

    /// # Safety
    /// The OpenGL context behind `gl` must be current on this thread, and `self`
    /// must come from it.
    unsafe fn delete(self, gl: &glow::Context) {
        unsafe {
            gl.delete_framebuffer(self.fbo);
            gl.delete_texture(self.texture);
        }
    }

    fn image(&self) -> slint::Image {
        // SAFETY: the texture stays alive until it is replaced or torn down,
        // and the UI gets a new image before that happens.
        unsafe {
            slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(
                self.texture.0,
                (self.width, self.height).into(),
            )
            .build()
        }
    }
}

/// What [`VideoRenderer::render`] drew.
pub struct Frame {
    pub video: slint::Image,
    /// The picture's soft copy, when ambient light asked for it.
    pub ambient: Option<slint::Image>,
}

/// Size the picture is first copied to, and the step of its mipmaps
/// (halved each time) that becomes the glow: 512×256 down to 16×8.
const GLOW_FROM: (u32, u32) = (512, 256);
const GLOW_LEVEL: i32 = 5;

/// Makes the glow of ambient light: the picture averaged down to a few
/// colours. Shown stretched over the window, the GPU's smoothing blurs it.
struct Glow {
    /// Mipmapped copy of the picture, with a framebuffer on its full size and
    /// one on the small step.
    copy: glow::Texture,
    copy_fbo: glow::Framebuffer,
    small_fbo: glow::Framebuffer,
    out: Target,
}

impl Glow {
    /// `None` when the driver is too old (framebuffer copies need OpenGL 3)
    /// or refuses: there is then no glow, only the usual black bars.
    ///
    /// # Safety
    /// The OpenGL context behind `gl` must be current on this thread.
    unsafe fn new(gl: &glow::Context) -> Option<Self> {
        if gl.version().major < 3 {
            log::info!("ambient light needs OpenGL 3");
            return None;
        }
        unsafe {
            let copy = gl.create_texture().ok()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(copy));
            for (name, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_NEAREST),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
            }
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                GLOW_FROM.0 as i32,
                GLOW_FROM.1 as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            gl.generate_mipmap(glow::TEXTURE_2D);
            let out = Target::new(gl, GLOW_FROM.0 >> GLOW_LEVEL, GLOW_FROM.1 >> GLOW_LEVEL);
            let (copy_fbo, small_fbo) = (gl.create_framebuffer().ok(), gl.create_framebuffer().ok());
            let (Some(out), Some(copy_fbo), Some(small_fbo)) = (out, copy_fbo, small_fbo) else {
                gl.delete_texture(copy);
                return None;
            };
            let glow = Self { copy, copy_fbo, small_fbo, out };
            for (fbo, level) in [(copy_fbo, 0), (small_fbo, GLOW_LEVEL)] {
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
                gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(copy), level);
                let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
                if status != glow::FRAMEBUFFER_COMPLETE {
                    log::warn!("no ambient light: framebuffer incomplete (0x{status:x})");
                    glow.delete(gl);
                    return None;
                }
            }
            Some(glow)
        }
    }

    /// Makes the glow of the picture at `rect` (fractions) of `frame`.
    /// Call with the state mpv gets ([`SavedGlState::reset_for_mpv`]).
    ///
    /// # Safety
    /// The OpenGL context behind `gl` must be current on this thread, and `self`
    /// must come from it.
    unsafe fn draw(&self, gl: &glow::Context, frame: &Target, rect: [f32; 4]) {
        let (w, h) = (frame.width as f32, frame.height as f32);
        let [x, y, rw, rh] = rect;
        let from = [x * w, y * h, (x + rw) * w, (y + rh) * h].map(|v| v.round() as i32);
        let copy = |src: glow::Framebuffer, s: [i32; 4], dst: glow::Framebuffer, d: (u32, u32)| unsafe {
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(src));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(dst));
            gl.blit_framebuffer(
                s[0], s[1], s[2], s[3], 0, 0, d.0 as i32, d.1 as i32, glow::COLOR_BUFFER_BIT, glow::LINEAR,
            );
        };
        // mpv leaves its own state behind.
        unsafe { SavedGlState::reset_for_mpv(gl) };
        copy(frame.fbo, from, self.copy_fbo, GLOW_FROM);
        unsafe {
            gl.bind_texture(glow::TEXTURE_2D, Some(self.copy));
            gl.generate_mipmap(glow::TEXTURE_2D);
        }
        let out = (self.out.width, self.out.height);
        copy(self.small_fbo, [0, 0, out.0 as i32, out.1 as i32], self.out.fbo, out);
    }

    fn image(&self) -> slint::Image {
        self.out.image()
    }

    /// # Safety
    /// The OpenGL context behind `gl` must be current on this thread, and `self`
    /// must come from it.
    unsafe fn delete(self, gl: &glow::Context) {
        unsafe {
            gl.delete_framebuffer(self.copy_fbo);
            gl.delete_framebuffer(self.small_fbo);
            gl.delete_texture(self.copy);
            self.out.delete(gl);
        }
    }
}

/// GL state mpv may change and FemtoVG expects to keep.
struct SavedGlState {
    fbo: Option<glow::Framebuffer>,
    viewport: [i32; 4],
    program: Option<glow::Program>,
    vao: Option<glow::VertexArray>,
    array_buffer: Option<glow::Buffer>,
    active_texture: i32,
    /// 2D texture bound on each of the first `SAVED_TEXTURE_UNITS` units.
    textures: [Option<glow::Texture>; SAVED_TEXTURE_UNITS],
    blend: bool,
    scissor: bool,
    stencil: bool,
    depth: bool,
    cull: bool,
    color_mask: [bool; 4],
    unpack: [i32; 4],
    unpack_buffer: Option<glow::Buffer>,
}

const UNPACK_PARAMS: [u32; 4] = [
    glow::UNPACK_ALIGNMENT,
    glow::UNPACK_ROW_LENGTH,
    glow::UNPACK_SKIP_PIXELS,
    glow::UNPACK_SKIP_ROWS,
];
const UNPACK_DEFAULTS: [i32; 4] = [4, 0, 0, 0];

/// mpv binds its plane textures on several units and FemtoVG uses units 0
/// to 2 (image, mask, ...) and caches what it bound there. If those bindings
/// aren't put back, FemtoVG can sample one of mpv's internal textures as a
/// mask, which shows up as a black or garbled video (seen after seeks).
const SAVED_TEXTURE_UNITS: usize = 8;

/// # Safety
/// The OpenGL context behind `gl` must be current on this thread.
unsafe fn set_enabled(gl: &glow::Context, cap: u32, on: bool) {
    unsafe { if on { gl.enable(cap) } else { gl.disable(cap) } }
}

impl SavedGlState {
    /// # Safety
    /// The OpenGL context behind `gl` must be current on this thread.
    unsafe fn save(gl: &glow::Context) -> Self {
        unsafe {
            let active_texture = gl.get_parameter_i32(glow::ACTIVE_TEXTURE);
            let textures = std::array::from_fn(|unit| {
                gl.active_texture(glow::TEXTURE0 + unit as u32);
                gl.get_parameter_texture(glow::TEXTURE_BINDING_2D)
            });
            gl.active_texture(glow::TEXTURE0);
            let mut viewport = [0; 4];
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
            Self {
                fbo: gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING),
                viewport,
                program: gl.get_parameter_program(glow::CURRENT_PROGRAM),
                vao: gl.get_parameter_vertex_array(glow::VERTEX_ARRAY_BINDING),
                array_buffer: gl.get_parameter_buffer(glow::ARRAY_BUFFER_BINDING),
                active_texture,
                textures,
                blend: gl.is_enabled(glow::BLEND),
                scissor: gl.is_enabled(glow::SCISSOR_TEST),
                stencil: gl.is_enabled(glow::STENCIL_TEST),
                depth: gl.is_enabled(glow::DEPTH_TEST),
                cull: gl.is_enabled(glow::CULL_FACE),
                color_mask: gl.get_parameter_bool_array::<4>(glow::COLOR_WRITEMASK),
                unpack: UNPACK_PARAMS.map(|p| gl.get_parameter_i32(p)),
                unpack_buffer: gl.get_parameter_buffer(glow::PIXEL_UNPACK_BUFFER_BINDING),
            }
        }
    }

    /// Puts the state into the defaults mpv expects. FemtoVG uses stencil
    /// and scissor tests, colour masks and pixel-store values, which mpv does
    /// not reset itself.
    ///
    /// # Safety
    /// The OpenGL context behind `gl` must be current on this thread.
    unsafe fn reset_for_mpv(gl: &glow::Context) {
        unsafe {
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::STENCIL_TEST);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::BLEND);
            gl.color_mask(true, true, true, true);
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            gl.use_program(None);
            gl.active_texture(glow::TEXTURE0);
            // FemtoVG leaves row length / skip values set after glyph atlas
            // uploads, which corrupts mpv's frame uploads.
            for (p, v) in UNPACK_PARAMS.iter().zip(UNPACK_DEFAULTS) {
                gl.pixel_store_i32(*p, v);
            }
            gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
        }
    }

    /// # Safety
    /// The OpenGL context behind `gl` must be current on this thread, and `self`
    /// must come from it.
    unsafe fn restore(&self, gl: &glow::Context) {
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, self.fbo);
            gl.viewport(
                self.viewport[0],
                self.viewport[1],
                self.viewport[2],
                self.viewport[3],
            );
            gl.use_program(self.program);
            gl.bind_vertex_array(self.vao);
            gl.bind_buffer(glow::ARRAY_BUFFER, self.array_buffer);
            for (unit, texture) in self.textures.iter().enumerate() {
                gl.active_texture(glow::TEXTURE0 + unit as u32);
                gl.bind_texture(glow::TEXTURE_2D, *texture);
            }
            gl.active_texture(self.active_texture as u32);
            set_enabled(gl, glow::BLEND, self.blend);
            set_enabled(gl, glow::SCISSOR_TEST, self.scissor);
            set_enabled(gl, glow::STENCIL_TEST, self.stencil);
            set_enabled(gl, glow::DEPTH_TEST, self.depth);
            set_enabled(gl, glow::CULL_FACE, self.cull);
            let [r, g, b, a] = self.color_mask;
            gl.color_mask(r, g, b, a);
            for (p, v) in UNPACK_PARAMS.iter().zip(self.unpack) {
                gl.pixel_store_i32(*p, v);
            }
            gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, self.unpack_buffer);
        }
    }
}

fn is_software_renderer(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["llvmpipe", "softpipe", "swiftshader", "software rasterizer"]
        .iter()
        .any(|s| name.contains(s))
}

pub struct VideoRenderer {
    gl: glow::Context,
    // Dropped before `mpv` (which is 'static), while the GL context is current.
    render_ctx: RenderContext<'static>,
    targets: [Option<Target>; 2],
    front: usize,
    frame_pending: Arc<AtomicBool>,
    /// The picture made tiny and soft, for ambient light. `None` until it is
    /// first wanted; `ambient_failed`: this driver can't make it.
    glow: Option<Glow>,
    ambient_failed: bool,
    /// The ambient light the last frame was drawn with.
    last_ambient: Option<[f32; 4]>,
    /// A size the video texture couldn't be created at: not retried every
    /// frame (each try logs an error).
    failed_size: Option<(u32, u32)>,
}

impl VideoRenderer {
    /// Call from `RenderingSetup`. `request_redraw` is called from mpv's
    /// threads whenever a new frame is ready.
    pub fn new(
        mpv: &'static Mpv,
        get_proc_address: &dyn Fn(&CStr) -> *const c_void,
        request_redraw: impl Fn() + Send + 'static,
    ) -> Result<Self, libmpv2::Error> {
        // SAFETY: Slint calls this with its GL context current, and
        // `get_proc_address` is that context's own loader.
        let gl = unsafe { glow::Context::from_loader_function_cstr(|s| get_proc_address(s)) };

        // SAFETY: erase the lifetime; see `GlLoader`.
        let loader = GlLoader(unsafe {
            std::mem::transmute::<
                *const (dyn Fn(&CStr) -> *const c_void + '_),
                *const (dyn Fn(&CStr) -> *const c_void + 'static),
            >(get_proc_address as *const _)
        });

        // Software OpenGL (llvmpipe in VMs and CI, no GPU drivers): mpv's
        // LUT-based scalers intermittently render a black picture there, and
        // they're too slow anyway. Use mpv's "fast" profile (bilinear).
        // SAFETY: the context `gl` was just loaded from is current.
        let renderer = unsafe { gl.get_parameter_string(glow::RENDERER) };
        if is_software_renderer(&renderer) && std::env::var_os("KURAGARI_MPV_OPTS").is_none() {
            log::info!("software OpenGL ({renderer}): using mpv's fast profile");
            if let Err(e) = mpv.command("apply-profile", &["fast"]) {
                log::warn!("apply-profile fast: {e}");
            }
        }

        // mpv creates GL objects while setting up, so give it clean state.
        // SAFETY: the same context stays current for all of this function.
        let saved = unsafe { SavedGlState::save(&gl) };
        unsafe { SavedGlState::reset_for_mpv(&gl) };
        let render_ctx = mpv.create_render_context(vec![
            RenderParam::ApiType(RenderParamApiType::OpenGl),
            RenderParam::InitParams(OpenGLInitParams {
                get_proc_address: mpv_get_proc_address,
                ctx: loader,
            }),
        ]);
        unsafe { saved.restore(&gl) };
        let mut render_ctx = render_ctx?;

        let frame_pending = Arc::new(AtomicBool::new(true));
        let flag = frame_pending.clone();
        render_ctx.set_update_callback(move || {
            // Must not call mpv here.
            flag.store(true, Ordering::Release);
            request_redraw();
        });

        Ok(Self {
            gl,
            render_ctx,
            targets: [None, None],
            front: 0,
            frame_pending,
            glow: None,
            ambient_failed: false,
            last_ambient: None,
            failed_size: None,
        })
    }

    /// Call from `BeforeRendering`. Returns a new image when the video frame
    /// changed, or `None` to keep showing the current one. `ambient`: where
    /// the picture is in the frame (fractions), to make its glow as well.
    pub fn render(&mut self, width: u32, height: u32, ambient: Option<[f32; 4]>) -> Option<Frame> {
        if width == 0 || height == 0 {
            return None;
        }

        let resized = self.targets[self.front]
            .as_ref()
            .is_none_or(|t| t.width != width || t.height != height);

        let mut new_frame = false;
        if self.frame_pending.swap(false, Ordering::AcqRel) {
            // mpv_render_context_update() can run queued VO work, such as
            // (re)creating the video plane textures after a file loads or a
            // seek, so it needs the same clean GL state as rendering.
            // Without this, whether the video shows depended on timing.
            // SAFETY: Slint calls this while it renders, with its context (the
            // one `self.gl` was loaded from) current.
            let flags = unsafe {
                let saved = SavedGlState::save(&self.gl);
                SavedGlState::reset_for_mpv(&self.gl);
                let flags = self.render_ctx.update();
                saved.restore(&self.gl);
                flags
            };
            match flags {
                Ok(flags) => new_frame = flags & mpv_render_update::Frame != 0,
                Err(e) => log::warn!("mpv render update failed: {e}"),
            }
        }
        // Ambient light switched on while paused: draw the same frame again.
        let relit = ambient.is_some() && ambient != self.last_ambient;
        self.last_ambient = ambient;
        if !new_frame && !resized && !relit {
            return None;
        }

        let gl = &self.gl;
        let back = 1 - self.front;
        // SAFETY: as above; the targets and the glow were made in this context.
        unsafe {
            let needs_new = self.targets[back]
                .as_ref()
                .is_none_or(|t| t.width != width || t.height != height);
            if needs_new {
                if self.failed_size == Some((width, height)) {
                    return None;
                }
                if let Some(old) = self.targets[back].take() {
                    old.delete(gl);
                }
                self.targets[back] = Target::new(gl, width, height);
                self.failed_size = self.targets[back].is_none().then_some((width, height));
            }
            // Couldn't create it (logged): keep showing what we have.
            let target = self.targets[back].as_ref()?;

            let saved = SavedGlState::save(gl);
            SavedGlState::reset_for_mpv(gl);
            // flip = false: mpv writes the top row first, which matches the
            // texture's default top-left origin in Slint.
            if let Err(e) = self.render_ctx.render::<GlLoader>(
                target.fbo.0.get() as i32,
                width as i32,
                height as i32,
                false,
            ) {
                log::warn!("mpv render failed: {e}");
            }
            if let Some(rect) = ambient
                && !self.ambient_failed
            {
                if self.glow.is_none() {
                    self.glow = Glow::new(gl);
                    self.ambient_failed = self.glow.is_none();
                }
                if let Some(glow) = &self.glow {
                    glow.draw(gl, target, rect);
                }
            }
            saved.restore(gl);
        }

        self.front = back;
        let video = self.targets[self.front].as_ref()?.image();
        Some(Frame { video, ambient: ambient.and(self.glow.as_ref()).map(Glow::image) })
    }

    /// Call from `RenderingTeardown`.
    pub fn destroy(mut self) {
        for t in self.targets.iter_mut() {
            if let Some(t) = t.take() {
                // SAFETY: called from `RenderingTeardown`, with the context the
                // target was made in still current.
                unsafe { t.delete(&self.gl) };
            }
        }
        if let Some(g) = self.glow.take() {
            // SAFETY: as for the targets.
            unsafe { g.delete(&self.gl) };
        }
        // render_ctx is dropped here, with the GL context still current.
    }
}
