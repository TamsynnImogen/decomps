//! The few SDL3 (3.2) functions the platform layer uses, declared by hand
//! from the SDL headers so the workspace needs no binding crate.
#![allow(non_camel_case_types, dead_code)]

use std::ffi::{c_char, c_int, c_void};

pub enum SDL_Window {}
pub enum SDL_Renderer {}
pub enum SDL_Texture {}
pub enum SDL_Gamepad {}
pub enum SDL_AudioStream {}

pub const SDL_INIT_AUDIO: u32 = 0x10;
pub const SDL_INIT_VIDEO: u32 = 0x20;
pub const SDL_INIT_GAMEPAD: u32 = 0x2000;
pub const SDL_INIT_EVENTS: u32 = 0x4000;
pub const SDL_WINDOW_RESIZABLE: u64 = 0x20;
pub const SDL_PIXELFORMAT_XRGB8888: u32 = 0x1616_1804;
pub const SDL_TEXTUREACCESS_STREAMING: c_int = 1;
pub const SDL_SCALEMODE_NEAREST: c_int = 0;
pub const SDL_LOGICAL_PRESENTATION_LETTERBOX: c_int = 2;
pub const SDL_LOGICAL_PRESENTATION_INTEGER_SCALE: c_int = 4;
pub const SDL_EVENT_QUIT: u32 = 0x100;
pub const SDL_AUDIO_S16LE: u32 = 0x8010;
pub const SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK: u32 = 0xFFFF_FFFF;

// SDL_Scancode values (USB usage page 7).
pub const SC_A: usize = 4;
pub const SC_C: usize = 6;
pub const SC_D: usize = 7;
pub const SC_S: usize = 22;
pub const SC_X: usize = 27;
pub const SC_Z: usize = 29;
pub const SC_RETURN: usize = 40;
pub const SC_ESCAPE: usize = 41;
pub const SC_RIGHT: usize = 79;
pub const SC_LEFT: usize = 80;
pub const SC_DOWN: usize = 81;
pub const SC_UP: usize = 82;

// SDL_GamepadButton / SDL_GamepadAxis.
pub const GP_SOUTH: c_int = 0;
pub const GP_EAST: c_int = 1;
pub const GP_WEST: c_int = 2;
pub const GP_START: c_int = 6;
pub const GP_DPAD_UP: c_int = 11;
pub const GP_DPAD_DOWN: c_int = 12;
pub const GP_DPAD_LEFT: c_int = 13;
pub const GP_DPAD_RIGHT: c_int = 14;
pub const GP_AXIS_LEFTX: c_int = 0;
pub const GP_AXIS_LEFTY: c_int = 1;

/// SDL_Event is a 128-byte union; only `type` (offset 0) is read here.
#[repr(C, align(8))]
pub struct SDL_Event {
    pub kind: u32,
    pub rest: [u8; 124],
}

#[repr(C)]
pub struct SDL_AudioSpec {
    pub format: u32,
    pub channels: c_int,
    pub freq: c_int,
}

extern "C" {
    pub fn SDL_Init(flags: u32) -> bool;
    pub fn SDL_Quit();
    pub fn SDL_GetError() -> *const c_char;
    pub fn SDL_free(mem: *mut c_void);
    pub fn SDL_GetCurrentVideoDriver() -> *const c_char;
    pub fn SDL_GetCurrentAudioDriver() -> *const c_char;

    pub fn SDL_CreateWindow(title: *const c_char, w: c_int, h: c_int, flags: u64) -> *mut SDL_Window;
    pub fn SDL_DestroyWindow(w: *mut SDL_Window);
    pub fn SDL_CreateRenderer(w: *mut SDL_Window, name: *const c_char) -> *mut SDL_Renderer;
    pub fn SDL_DestroyRenderer(r: *mut SDL_Renderer);
    pub fn SDL_SetRenderVSync(r: *mut SDL_Renderer, vsync: c_int) -> bool;
    pub fn SDL_SetRenderLogicalPresentation(r: *mut SDL_Renderer, w: c_int, h: c_int, mode: c_int) -> bool;
    pub fn SDL_SetRenderDrawColor(r: *mut SDL_Renderer, red: u8, g: u8, b: u8, a: u8) -> bool;
    pub fn SDL_RenderClear(r: *mut SDL_Renderer) -> bool;
    pub fn SDL_RenderTexture(r: *mut SDL_Renderer, t: *mut SDL_Texture, src: *const c_void, dst: *const c_void) -> bool;
    pub fn SDL_RenderPresent(r: *mut SDL_Renderer) -> bool;
    pub fn SDL_CreateTexture(r: *mut SDL_Renderer, format: u32, access: c_int, w: c_int, h: c_int) -> *mut SDL_Texture;
    pub fn SDL_DestroyTexture(t: *mut SDL_Texture);
    pub fn SDL_SetTextureScaleMode(t: *mut SDL_Texture, mode: c_int) -> bool;
    pub fn SDL_UpdateTexture(t: *mut SDL_Texture, rect: *const c_void, pixels: *const c_void, pitch: c_int) -> bool;

    pub fn SDL_PollEvent(e: *mut SDL_Event) -> bool;
    pub fn SDL_GetKeyboardState(numkeys: *mut c_int) -> *const bool;
    pub fn SDL_GetGamepads(count: *mut c_int) -> *mut u32;
    pub fn SDL_OpenGamepad(id: u32) -> *mut SDL_Gamepad;
    pub fn SDL_CloseGamepad(g: *mut SDL_Gamepad);
    pub fn SDL_GetGamepadButton(g: *mut SDL_Gamepad, button: c_int) -> bool;
    pub fn SDL_GetGamepadAxis(g: *mut SDL_Gamepad, axis: c_int) -> i16;

    pub fn SDL_OpenAudioDeviceStream(dev: u32, spec: *const SDL_AudioSpec, cb: *const c_void, user: *mut c_void) -> *mut SDL_AudioStream;
    pub fn SDL_ResumeAudioStreamDevice(s: *mut SDL_AudioStream) -> bool;
    pub fn SDL_PutAudioStreamData(s: *mut SDL_AudioStream, buf: *const c_void, len: c_int) -> bool;
    pub fn SDL_GetAudioStreamQueued(s: *mut SDL_AudioStream) -> c_int;
    pub fn SDL_DestroyAudioStream(s: *mut SDL_AudioStream);
}
