#![windows_subsystem = "windows"]
//! Drives the Corsair LCD Cap for Elite Capellix coolers (1b1c:0c39) without iCUE.
//!
//! vitreous                 the player; Windows starts it at sign-in
//! vitreous <scene>         auto, eye, monitor or trailers
//! vitreous <file or URL>   anything ffmpeg can play, looped
//!
//! The window and the icon by the clock have the same choices. The choice is kept in screen.txt next
//! to the exe, and the player follows it at once. The trailers come from the film library whose folder is in
//! movies.txt, also next to it. While something is wrong, vitreous.log next to it says what.

mod eye;
mod gauge;
mod lanes;
mod letters;
mod meniscus;
mod pc;
mod picture;
mod tray;
mod window;

use hidapi::{HidApi, HidDevice};
use std::{
    env,
    error::Error,
    fs::{self, File},
    hash::{BuildHasher, RandomState},
    io::{BufRead, BufReader, Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError, sync_channel},
    thread,
    time::{Duration, Instant, SystemTime},
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const REPORT: usize = 1024;
const HEADER: usize = 8;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const LOOK: Duration = Duration::from_millis(500);
/// From one picture to the next. The cap shows one every 33.60 ms, whatever its size, and keeps the few that
/// come too soon; when those are too many it takes nothing for 100 ms. At a hair slower they never pile up.
const PACE: Duration = Duration::from_micros(33_650);

#[derive(Clone, PartialEq)]
enum Scene {
    /// HAL's eye, which shows what Claude is doing.
    Eye,
    /// What Meniscus reads about the CPU and the GPU.
    Monitor,
    /// One film's trailer after another. Chosen again, at another time, it goes on to the next.
    Trailers(SystemTime),
    File(String),
}

impl Scene {
    /// What was chosen, and the scene that makes now.
    fn now(choice: &Path) -> Result<(String, Scene)> {
        let chosen = fs::read_to_string(choice)?.trim().to_owned();
        let trailers = Scene::Trailers(fs::metadata(choice)?.modified()?);
        let scene = match chosen.as_str() {
            "eye" => Scene::Eye,
            "monitor" => Scene::Monitor,
            "trailers" => trailers,
            "auto" if pc::full_screen() => Scene::Monitor,
            "auto" if pc::claude() != pc::Claude::Quiet => Scene::Eye,
            "auto" if pc::untouched() > Duration::from_secs(600) => trailers,
            "auto" => Scene::Monitor,
            file => Scene::File(file.to_owned()),
        };
        Ok((chosen, scene))
    }
}

/// JPEGs for the screen. Whatever makes them stops when this is dropped.
struct Source {
    name: &'static str,
    title: String,
    frames: Receiver<Vec<u8>>,
    program: Option<Child>,
}

impl Source {
    fn start(scene: &Scene, exe: &Path, log: &File) -> Result<Source> {
        let (send, frames) = sync_channel(1);
        let (name, title, mut command) = match scene {
            Scene::Eye => {
                thread::spawn(|| eye::run(send));
                return Ok(Source { name: "eye", title: "HAL eye".into(), frames, program: None });
            }
            Scene::Monitor => {
                let meniscus = meniscus::Meniscus::open().map_err(|e| format!("Meniscus's readings: {e}"))?;
                thread::spawn(|| gauge::run(meniscus, send));
                return Ok(Source { name: "monitor", title: "System monitor".into(), frames, program: None });
            }
            Scene::Trailers(_) => {
                let (film, file) = trailer(&exe.with_file_name("movies.txt"))?;
                // Many have black bars above and below, which the closer cut leaves out.
                ("trailers", film, ffmpeg(&["-threads", "1", "-re", "-i"], &file, "crop=ih*3/4:ih*3/4,scale=480:480"))
            }
            Scene::File(file) => {
                let file = Path::new(file);
                let fit = "scale=480:480:force_original_aspect_ratio=increase,crop=480:480";
                let title = file.file_stem().unwrap_or_default().to_string_lossy().into();
                ("file", title, ffmpeg(&["-re", "-stream_loop", "-1", "-i"], file, fit))
            }
        };
        let mut program =
            command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(log.try_clone()?).creation_flags(CREATE_NO_WINDOW).spawn()?;
        let pictures = program.stdout.take().unwrap();
        thread::spawn(|| split(BufReader::new(pictures), send));
        Ok(Source { name, title, frames, program: Some(program) })
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        if let Some(program) = &mut self.program {
            // Either fails only when it has already ended.
            let _ = program.kill();
            let _ = program.wait();
        }
    }
}

/// Threads cost more than they give at this size. Only a film of the user's own may need them, to decode.
fn ffmpeg(before: &[&str], input: &Path, fit: &str) -> Command {
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg.args(["-nostdin", "-loglevel", "error", "-filter_threads", "1"]).args(before).arg(input).args(["-an", "-vf", fit]);
    ffmpeg.args(["-threads", "1", "-fpsmax", "30", "-pix_fmt", "yuvj420p", "-q:v", "4", "-f", "mjpeg", "pipe:1"]);
    ffmpeg
}

/// Any film and its trailer, by chance.
fn trailer(library: &Path) -> Result<(String, PathBuf)> {
    let movies = fs::read_to_string(library).map_err(|e| format!("{}: {e}", library.display()))?;
    let movies = movies.trim();
    let mut all = Vec::new();
    for film in fs::read_dir(movies).map_err(|e| format!("{movies}: {e}"))? {
        let film = film?;
        let trailers = film.path().join("trailers");
        if trailers.is_dir() {
            for file in fs::read_dir(trailers)? {
                all.push((film.file_name().to_string_lossy().into_owned(), file?.path()));
            }
        }
    }
    all.retain(|(_, file)| file.extension().is_some_and(|e| e == "mkv" || e == "mp4"));
    let chance = RandomState::new().hash_one(all.len()) as usize;
    all.get(chance % all.len().max(1)).cloned().ok_or_else(|| format!("no trailers in {movies}").into())
}

/// Cuts a stream of JPEGs into single ones: each ends with FF D9, which never comes up inside one.
fn split(mut pictures: impl BufRead + Read, send: SyncSender<Vec<u8>>) {
    let mut jpeg = Vec::new();
    while pictures.read_until(0xD9, &mut jpeg).is_ok_and(|n| n > 0) {
        if jpeg.ends_with(&[0xFF, 0xD9]) && send.send(std::mem::take(&mut jpeg)).is_err() {
            return;
        }
    }
}

fn show(cap: &HidDevice, jpeg: &[u8]) -> Result<()> {
    let last = jpeg.len().div_ceil(REPORT - HEADER) - 1;
    for (i, chunk) in jpeg.chunks(REPORT - HEADER).enumerate() {
        let mut report = [0; REPORT];
        // report id, image transfer, live framebuffer, last chunk of this frame
        report[..4].copy_from_slice(&[0x02, 0x05, 0x03, (i == last) as u8]);
        report[4..6].copy_from_slice(&(i as u16).to_le_bytes());
        report[6..8].copy_from_slice(&(chunk.len() as u16).to_le_bytes());
        report[HEADER..HEADER + chunk.len()].copy_from_slice(chunk);
        cap.write(&report)?;
    }
    Ok(())
}

/// Plays until something fails: the cap is gone during sleep, or a source ends without a picture.
fn play(exe: &Path, choice: &Path, log: &File, window: &SyncSender<Vec<u8>>) -> Result<()> {
    let cap = HidApi::new()?.open(0x1b1c, 0x0c39)?;
    let (mut chosen, mut scene) = Scene::now(choice)?;
    let mut seen = scene.clone();
    let mut shown = Source::start(&scene, exe, log)?;
    let mut coming: Option<Source> = None; // the next scene, which takes over with its first picture
    let mut empty = true; // nothing has come from `shown` yet
    let mut looked = Instant::now();
    let mut due = Instant::now(); // the next picture
    loop {
        if looked.elapsed() > LOOK {
            looked = Instant::now();
            // A scene counts when it is seen twice in a row, so a passing moment does not switch.
            let now;
            (chosen, now) = Scene::now(choice)?;
            if now != scene && now == seen {
                coming = Some(Source::start(&now, exe, log)?);
                scene = now.clone();
            }
            seen = now;
        }
        let next = match coming.as_ref().map(|source| source.frames.try_recv()) {
            None | Some(Err(TryRecvError::Empty)) => shown.frames.recv_timeout(Duration::from_millis(100)),
            Some(first) => {
                shown = coming.take().unwrap();
                empty = true;
                first.map_err(|_| RecvTimeoutError::Disconnected)
            }
        };
        match next {
            Ok(jpeg) => {
                thread::sleep(due.saturating_duration_since(Instant::now()));
                due = (due + PACE).max(Instant::now());
                show(&cap, &jpeg)?;
                empty = false;
                // Left out while no window looks, or when it can't keep up.
                let _ = window.try_send(window::message([&chosen, shown.name, &shown.title], &jpeg));
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) if empty => return Err("it ended without a picture".into()),
            Err(RecvTimeoutError::Disconnected) => {
                shown = Source::start(&scene, exe, log)?; // the next trailer
                empty = true;
            }
        }
    }
}

fn choice() -> PathBuf {
    env::current_exe().unwrap().with_file_name("screen.txt")
}

/// Written beside the choice, then swapped in, so the player never reads half of it.
fn choose(scene: &str) -> Result<()> {
    let new = choice().with_extension("new");
    fs::write(&new, scene)?;
    Ok(fs::rename(new, choice())?)
}

fn player() {
    let exe = env::current_exe().unwrap();
    let (window, messages) = sync_channel(1);
    thread::spawn(|| window::serve(messages));
    loop {
        let mut log = File::create(exe.with_extension("log")).unwrap();
        if let Err(e) = play(&exe, &choice(), &log, &window) {
            writeln!(log, "{e}").unwrap();
        }
        thread::sleep(Duration::from_secs(3));
    }
}

fn main() -> Result<()> {
    if let Some(chosen) = env::args().nth(1) {
        return choose(&chosen);
    }
    if pc::first() {
        pc::keep_up();
        thread::spawn(player);
        tray::run();
    }
    Ok(())
}