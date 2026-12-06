//! Platform layer: window and framebuffer presentation, input devices and
//! the audio device, on SDL3.
//!
//! The simulation never sees SDL: it gets [`coi_engine::input::Buttons`]
//! from [`Platform::poll`], hands a finished 0RGB framebuffer to
//! [`Video::present`] and pushes signed 16-bit stereo samples to
//! [`Audio::push`]. Everything here is a thin, replaceable shell.
//!
//! SDL is built by `tools/build/setup_sdl3.sh` into `build/sdl3`; tests run
//! headless with `SDL_VIDEO_DRIVER=offscreen` and `SDL_AUDIO_DRIVER=dummy`.

mod ffi;

use coi_engine::input::Buttons;
use std::ffi::{CStr, CString};
use std::ptr;

/// An SDL error, with SDL's message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}

fn sdl_error(what: &str) -> Error {
    // SAFETY: SDL_GetError always returns a valid C string.
    let msg = unsafe { CStr::from_ptr(ffi::SDL_GetError()) }.to_string_lossy();
    Error(format!("{what}: {msg}"))
}

fn driver_name(p: *const std::ffi::c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        // SAFETY: SDL returns a static C string or null.
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }
}

/// How the logical framebuffer is scaled into the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scaling {
    /// Largest whole multiple that fits (pixel-exact).
    Integer,
    /// Fill the window keeping the aspect ratio.
    Letterbox,
}

/// The initialised SDL subsystems. Only one may exist at a time.
pub struct Platform {
    pads: Vec<*mut ffi::SDL_Gamepad>,
    quit: bool,
}

impl Platform {
    /// Initialise video, audio, events and gamepads.
    pub fn init() -> Result<Platform, Error> {
        let flags = ffi::SDL_INIT_VIDEO | ffi::SDL_INIT_AUDIO | ffi::SDL_INIT_GAMEPAD | ffi::SDL_INIT_EVENTS;
        // SAFETY: plain FFI call.
        if !unsafe { ffi::SDL_Init(flags) } {
            return Err(sdl_error("SDL_Init"));
        }
        Ok(Platform { pads: Vec::new(), quit: false })
    }

    pub fn video_driver(&self) -> String {
        driver_name(unsafe { ffi::SDL_GetCurrentVideoDriver() })
    }

    pub fn audio_driver(&self) -> String {
        driver_name(unsafe { ffi::SDL_GetCurrentAudioDriver() })
    }

    /// Process pending events and read the keyboard and every gamepad.
    ///
    /// Keyboard: arrows, A/S/D (or Z/X/C) = A/B/C, Enter = Start.
    /// Gamepad: D-pad or left stick, West/South/East = A/B/C, Start.
    /// Opposite directions cancel ([`Buttons::without_opposites`]).
    pub fn poll(&mut self) -> Buttons {
        let mut ev = ffi::SDL_Event { kind: 0, rest: [0; 124] };
        // SAFETY: ev is a properly sized, aligned SDL_Event.
        while unsafe { ffi::SDL_PollEvent(&mut ev) } {
            if ev.kind == ffi::SDL_EVENT_QUIT {
                self.quit = true;
            }
        }
        self.refresh_pads();
        let mut b = Buttons::NONE;
        let mut n = 0;
        // SAFETY: SDL owns the array; it is valid until the next pump and
        // holds `n` entries.
        let keys = unsafe { ffi::SDL_GetKeyboardState(&mut n) };
        if !keys.is_null() {
            let keys = unsafe { std::slice::from_raw_parts(keys, n as usize) };
            let k = |sc: usize| keys.get(sc).copied().unwrap_or(false);
            for (sc, btn) in [
                (ffi::SC_UP, Buttons::UP),
                (ffi::SC_DOWN, Buttons::DOWN),
                (ffi::SC_LEFT, Buttons::LEFT),
                (ffi::SC_RIGHT, Buttons::RIGHT),
                (ffi::SC_A, Buttons::A),
                (ffi::SC_Z, Buttons::A),
                (ffi::SC_S, Buttons::B),
                (ffi::SC_X, Buttons::B),
                (ffi::SC_D, Buttons::C),
                (ffi::SC_C, Buttons::C),
                (ffi::SC_RETURN, Buttons::START),
            ] {
                if k(sc) {
                    b = b.union(btn);
                }
            }
            if k(ffi::SC_ESCAPE) {
                self.quit = true;
            }
        }
        for &g in &self.pads {
            // SAFETY: g is an open gamepad.
            let btn = |x| unsafe { ffi::SDL_GetGamepadButton(g, x) };
            let axis = |x| unsafe { ffi::SDL_GetGamepadAxis(g, x) };
            for (x, bit) in [
                (ffi::GP_DPAD_UP, Buttons::UP),
                (ffi::GP_DPAD_DOWN, Buttons::DOWN),
                (ffi::GP_DPAD_LEFT, Buttons::LEFT),
                (ffi::GP_DPAD_RIGHT, Buttons::RIGHT),
                (ffi::GP_WEST, Buttons::A),
                (ffi::GP_SOUTH, Buttons::B),
                (ffi::GP_EAST, Buttons::C),
                (ffi::GP_START, Buttons::START),
            ] {
                if btn(x) {
                    b = b.union(bit);
                }
            }
            const DEAD: i16 = 12_000;
            let (ax, ay) = (axis(ffi::GP_AXIS_LEFTX), axis(ffi::GP_AXIS_LEFTY));
            if ax < -DEAD { b = b.union(Buttons::LEFT) }
            if ax > DEAD { b = b.union(Buttons::RIGHT) }
            if ay < -DEAD { b = b.union(Buttons::UP) }
            if ay > DEAD { b = b.union(Buttons::DOWN) }
        }
        b.without_opposites()
    }

    /// True once the window was closed or Escape pressed.
    pub fn quit_requested(&self) -> bool {
        self.quit
    }

    fn refresh_pads(&mut self) {
        let mut n = 0;
        // SAFETY: the returned array is freed with SDL_free.
        let ids = unsafe { ffi::SDL_GetGamepads(&mut n) };
        if ids.is_null() {
            return;
        }
        let count = n as usize;
        if count != self.pads.len() {
            for &g in &self.pads {
                unsafe { ffi::SDL_CloseGamepad(g) };
            }
            self.pads.clear();
            let ids_s = unsafe { std::slice::from_raw_parts(ids, count) };
            for &id in ids_s {
                let g = unsafe { ffi::SDL_OpenGamepad(id) };
                if !g.is_null() {
                    self.pads.push(g);
                }
            }
        }
        unsafe { ffi::SDL_free(ids.cast()) };
    }
}

impl Drop for Platform {
    fn drop(&mut self) {
        for &g in &self.pads {
            unsafe { ffi::SDL_CloseGamepad(g) };
        }
        unsafe { ffi::SDL_Quit() };
    }
}

/// A window showing one logical framebuffer (e.g. 320x224) scaled to fit.
pub struct Video {
    window: *mut ffi::SDL_Window,
    renderer: *mut ffi::SDL_Renderer,
    texture: *mut ffi::SDL_Texture,
    width: usize,
    height: usize,
}

impl Video {
    /// Open a window of `scale` times the logical size.
    pub fn open(_p: &Platform, title: &str, width: usize, height: usize, scale: usize, scaling: Scaling) -> Result<Video, Error> {
        let t = CString::new(title).map_err(|_| Error("title contains NUL".into()))?;
        unsafe {
            let window = ffi::SDL_CreateWindow(t.as_ptr(), (width * scale) as i32, (height * scale) as i32, ffi::SDL_WINDOW_RESIZABLE);
            if window.is_null() {
                return Err(sdl_error("SDL_CreateWindow"));
            }
            let renderer = ffi::SDL_CreateRenderer(window, ptr::null());
            if renderer.is_null() {
                ffi::SDL_DestroyWindow(window);
                return Err(sdl_error("SDL_CreateRenderer"));
            }
            ffi::SDL_SetRenderVSync(renderer, 1);
            let mode = match scaling {
                Scaling::Integer => ffi::SDL_LOGICAL_PRESENTATION_INTEGER_SCALE,
                Scaling::Letterbox => ffi::SDL_LOGICAL_PRESENTATION_LETTERBOX,
            };
            ffi::SDL_SetRenderLogicalPresentation(renderer, width as i32, height as i32, mode);
            let texture = ffi::SDL_CreateTexture(renderer, ffi::SDL_PIXELFORMAT_XRGB8888, ffi::SDL_TEXTUREACCESS_STREAMING, width as i32, height as i32);
            if texture.is_null() {
                ffi::SDL_DestroyRenderer(renderer);
                ffi::SDL_DestroyWindow(window);
                return Err(sdl_error("SDL_CreateTexture"));
            }
            ffi::SDL_SetTextureScaleMode(texture, ffi::SDL_SCALEMODE_NEAREST);
            Ok(Video { window, renderer, texture, width, height })
        }
    }

    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    /// Show a frame: `pixels` is width*height 0x00RRGGBB values.
    pub fn present(&mut self, pixels: &[u32]) -> Result<(), Error> {
        assert_eq!(pixels.len(), self.width * self.height, "framebuffer size");
        unsafe {
            if !ffi::SDL_UpdateTexture(self.texture, ptr::null(), pixels.as_ptr().cast(), (self.width * 4) as i32) {
                return Err(sdl_error("SDL_UpdateTexture"));
            }
            ffi::SDL_SetRenderDrawColor(self.renderer, 0, 0, 0, 255);
            ffi::SDL_RenderClear(self.renderer);
            if !ffi::SDL_RenderTexture(self.renderer, self.texture, ptr::null(), ptr::null()) {
                return Err(sdl_error("SDL_RenderTexture"));
            }
            if !ffi::SDL_RenderPresent(self.renderer) {
                return Err(sdl_error("SDL_RenderPresent"));
            }
        }
        Ok(())
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        unsafe {
            ffi::SDL_DestroyTexture(self.texture);
            ffi::SDL_DestroyRenderer(self.renderer);
            ffi::SDL_DestroyWindow(self.window);
        }
    }
}

/// The default playback device, fed with interleaved stereo i16 samples.
pub struct Audio {
    stream: *mut ffi::SDL_AudioStream,
    rate: u32,
}

impl Audio {
    pub fn open(_p: &Platform, rate: u32) -> Result<Audio, Error> {
        let spec = ffi::SDL_AudioSpec { format: ffi::SDL_AUDIO_S16LE, channels: 2, freq: rate as i32 };
        unsafe {
            let stream = ffi::SDL_OpenAudioDeviceStream(ffi::SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK, &spec, ptr::null(), ptr::null_mut());
            if stream.is_null() {
                return Err(sdl_error("SDL_OpenAudioDeviceStream"));
            }
            ffi::SDL_ResumeAudioStreamDevice(stream);
            Ok(Audio { stream, rate })
        }
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Queue interleaved stereo samples (L, R, L, R, ...).
    pub fn push(&mut self, samples: &[i16]) -> Result<(), Error> {
        let bytes = std::mem::size_of_val(samples) as i32;
        if !unsafe { ffi::SDL_PutAudioStreamData(self.stream, samples.as_ptr().cast(), bytes) } {
            return Err(sdl_error("SDL_PutAudioStreamData"));
        }
        Ok(())
    }

    /// Stereo frames still waiting to be played.
    pub fn queued_frames(&self) -> usize {
        (unsafe { ffi::SDL_GetAudioStreamQueued(self.stream) }.max(0) as usize) / 4
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        unsafe { ffi::SDL_DestroyAudioStream(self.stream) };
    }
}
