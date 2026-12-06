//! Headless smoke test: offscreen video, dummy audio. One test function,
//! because SDL may only be initialised once at a time.
use coi_engine::input::Buttons;
use coi_platform::{Audio, Platform, Scaling, Video};

#[test]
fn window_frames_input_audio() {
    std::env::set_var("SDL_VIDEO_DRIVER", "offscreen");
    std::env::set_var("SDL_AUDIO_DRIVER", "dummy");
    let mut p = Platform::init().expect("SDL_Init");
    assert_eq!(p.video_driver(), "offscreen");
    assert_eq!(p.audio_driver(), "dummy");
    let mut v = Video::open(&p, "coi test", 320, 224, 2, Scaling::Integer).expect("window");
    let mut fb = vec![0u32; 320 * 224];
    for f in 0..10u32 {
        fb.iter_mut().enumerate().for_each(|(i, px)| *px = (i as u32 * 7 + f) & 0xFFFFFF);
        v.present(&fb).expect("present");
    }
    assert_eq!(p.poll(), Buttons::NONE);
    assert!(!p.quit_requested());
    let mut a = Audio::open(&p, 48_000).expect("audio");
    let tone: Vec<i16> = (0..4800).flat_map(|i| {
        let s = ((i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 8000.0) as i16;
        [s, s]
    }).collect();
    a.push(&tone).expect("push");
    assert!(a.queued_frames() <= 4800);
}
