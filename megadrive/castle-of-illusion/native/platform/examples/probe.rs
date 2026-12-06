//! Report which SDL drivers the session gets, without opening a window.
//! Opens the default audio device and queues 0.1 s of silence.
fn main() {
    let p = coi_platform::Platform::init().expect("SDL_Init");
    println!("video driver: {}", p.video_driver());
    let mut a = coi_platform::Audio::open(&p, 48_000).expect("audio device");
    a.push(&vec![0i16; 9600]).expect("push");
    println!("audio driver: {}", p.audio_driver());
}
