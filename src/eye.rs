//! HAL's eye: a wide-angle lens in a silver rim, with lids of dark metal under the glass. What shines
//! inside moves behind what is mirrored in the glass, so it has depth when it looks around.
//!
//! Its pupil is an aperture. It narrows in bright light and to read, opens when curious, and is never
//! quite still. When a glance lands, the lens goes a little too far, comes back and settles.
//!
//! What Claude is doing sets its light: low when quiet, waves and a light round the rim while it works,
//! a flare when a session has just finished, an amber heartbeat when one needs an answer. For each of
//! these it shifts through a few faces.

use crate::{
    lanes::{LANES, Lanes},
    pc::{self, Claude},
};
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use std::{
    array::from_fn,
    f32::consts::TAU,
    hash::{BuildHasher, RandomState},
    sync::mpsc::SyncSender,
};

const SIZE: usize = 480;
const FPS: u32 = 30;
const STEP: f32 = 1.0 / FPS as f32;
const SPOKE: usize = 1024; // steps from the eye's middle outward
const REACH: f32 = 1.05; // how far that is; the screen's edge is 1
const GLASS: f32 = 0.848; // where the glass meets the rim
const BLADES: usize = 8;
const HOUSING: f32 = 0.262; // the ring the blades sit in

/// The eye's light. It glides from one to the next.
#[derive(Clone, Copy)]
struct Mood {
    glow: f32,
    amber: f32, // 0 red to 1 amber
    waves: f32, // that run out through the lens
    sweep: f32, // the light that circles the rim
    rim: f32,   // light all round it
    breath: f32,
    heart: f32,
    pace: f32, // breaths or heartbeats a second
}

impl Mood {
    fn of(claude: Claude) -> Mood {
        let quiet = Mood { glow: 0.45, amber: 0.0, waves: 0.0, sweep: 0.0, rim: 0.0, breath: 0.16, heart: 0.0, pace: 0.15 };
        match claude {
            Claude::Quiet => quiet,
            Claude::Working => Mood { glow: 0.90, waves: 1.0, sweep: 1.0, rim: 0.02, breath: 0.10, pace: 0.45, ..quiet },
            Claude::Done => Mood { glow: 1.50, rim: 0.40, breath: 0.04, ..quiet },
            Claude::NeedsYou => Mood { glow: 0.85, amber: 1.0, rim: 0.12, breath: 0.0, heart: 1.0, pace: 0.80, ..quiet },
        }
    }

    fn follow(&mut self, to: Mood, share: f32) {
        for (value, to) in [
            (&mut self.glow, to.glow),
            (&mut self.amber, to.amber),
            (&mut self.waves, to.waves),
            (&mut self.sweep, to.sweep),
            (&mut self.rim, to.rim),
            (&mut self.breath, to.breath),
            (&mut self.heart, to.heart),
            (&mut self.pace, to.pace),
        ] {
            *value += (to - *value) * share;
        }
    }
}

/// An expression.
#[derive(Clone, Copy)]
struct Face {
    top: f32,       // how far the upper lid has come down: 0 open, 1 all the way
    bottom: f32,    // the lower one, up
    tilt: f32,      // of both, in radians
    wide: f32,      // the pupil, in dim light: 0 as narrow as it goes, 1 wide open
    look: [f32; 2], // where to, from the middle; the glass ends at 1
    roam: f32,      // how far from there its glances go
    haste: f32,     // of the pupil and the focus
    reads: bool,    // line after line
}

const fn face(top: f32, bottom: f32, tilt: f32, wide: f32, look: [f32; 2], roam: f32) -> Face {
    Face { top, bottom, tilt, wide, look, roam, haste: 7.0, reads: false }
}

/// The first of each is how it reacts; after that they follow in any order.
const QUIET: &[Face] = &[
    face(0.14, 0.05, 0.00, 0.50, [0.0, 0.0], 0.6), // calm
    Face { haste: 3.5, ..face(0.42, 0.12, 0.00, 0.62, [0.0, 0.35], 0.2) }, // drowsy
    face(0.05, 0.02, 0.16, 0.85, [0.0, -0.1], 1.0), // nosy
    Face { haste: 2.2, ..face(0.60, 0.28, 0.05, 0.40, [0.05, 0.5], 0.05) }, // dozing off
];
const WORKING: &[Face] = &[
    Face { reads: true, ..face(0.25, 0.21, 0.00, 0.28, [0.0, 0.0], 0.0) }, // reading
    face(0.03, 0.00, -0.20, 1.00, [0.1, -0.1], 0.9),                       // curious
    face(0.16, 0.10, 0.10, 0.60, [0.55, -0.60], 0.15),                     // thinking it over
    face(0.36, 0.16, 0.24, 0.35, [-0.1, 0.1], 0.4),                        // doubtful
    face(0.31, 0.29, 0.00, 0.15, [0.0, 0.0], 0.1),                         // concentrating
];
const DONE: &[Face] = &[
    face(0.05, 0.57, 0.00, 0.95, [0.0, -1.10], 0.0),   // smiling
    face(0.08, 0.51, -0.15, 0.85, [0.1, -0.95], 0.15), // pleased
    face(0.24, 0.30, 0.10, 0.65, [0.0, 0.0], 0.2),     // proud
];
const NEEDS_YOU: &[Face] = &[
    face(0.00, 0.00, 0.00, 1.10, [0.0, 0.0], 0.0),   // wide-eyed
    face(0.20, 0.03, 0.30, 0.95, [0.0, 0.0], 0.05),  // asking
    face(0.33, 0.12, 0.00, 0.50, [0.75, 0.05], 0.1), // looking away, bored of waiting
    face(0.18, 0.03, -0.30, 1.00, [0.0, 0.0], 0.05), // still asking
];

fn faces(claude: Claude) -> &'static [Face] {
    match claude {
        Claude::Quiet => QUIET,
        Claude::Working => WORKING,
        Claude::Done => DONE,
        Claude::NeedsYou => NEEDS_YOU,
    }
}

fn bell(x: f32, middle: f32, width: f32) -> f32 {
    (-((x - middle) / width).powi(2)).exp()
}

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

struct Chance(u32);

impl Chance {
    fn between(&mut self, from: f32, to: f32) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        from + (to - from) * (self.0 >> 8) as f32 / (1 << 24) as f32
    }
}

/// Something with weight that is pulled to where it should be, and goes too far the less it is held back.
#[derive(Clone, Copy, Default)]
struct Spring {
    at: f32,
    speed: f32,
}

impl Spring {
    fn step(&mut self, to: f32, haste: f32, held: f32) {
        const PARTS: u32 = 4;
        let step = STEP / PARTS as f32;
        for _ in 0..PARTS {
            self.speed += (haste * haste * (to - self.at) - held * haste * self.speed) * step;
            self.at += self.speed * step;
        }
    }
}

/// What never changes about a pixel.
#[derive(Clone, Copy)]
struct Pixel {
    at: [f32; 2],
    glass: f32,      // how much of the lens shows there
    ring: f32,       // how much the edges of the lenses catch there
    lid: f32,        // the light on a lid there
    still: [f32; 3], // the light on the metal, and what is mirrored in the glass
    rim: f32,        // how much it catches of the light on the rim
    out: [f32; 2],   // the way there from the middle
    grain: f32,      // hides the steps in dark gradients
}

impl Pixel {
    fn at(i: usize) -> Pixel {
        let half = SIZE as f32 / 2.0;
        let (x, y) = (((i % SIZE) as f32 + 0.5) / half - 1.0, ((i / SIZE) as f32 + 0.5) / half - 1.0);
        let r = x.hypot(y);
        let out = [x / r, y / r];
        let lit = -0.5 * out[0] - 0.866 * out[1]; // toward the light, up and to the left
        let glass = 1.0 - smooth(GLASS - 0.010, GLASS + 0.008, r);
        let metal = smooth(0.866, 0.876, r) * (1.0 - smooth(0.984, 0.998, r));

        // Turned things shine in streaks that fan out from the middle: the rim, and more softly the lenses.
        let around = out[1].atan2(out[0]);
        let fan = (0.5 + 0.5 * (around * 2.0 + 0.55).cos()).powi(5);
        let fine = 0.5 + 0.5 * (around * 7.0 + 1.3 * (around * 3.0).sin()).cos();
        let turned = 0.006 + 0.17 * lit.max(0.0).powi(7) + 0.055 * (-lit).max(0.0).powi(12) + 0.030 * fan * fine;
        let curve = 0.45 + 0.55 * bell(r, 0.918, 0.040);
        let bevels = (0.9 * bell(r, 0.882, 0.0045) + bell(r, 0.976, 0.0055))
            * (0.018 + 0.60 * lit.max(0.0).powi(4) + 0.10 * (-lit).max(0.0).powi(6));
        // The room in the dome: a window above, bent along the glass and parted by its bars, and its echo below.
        let turn = (-out[0] * 0.866 + out[1] * 0.5).atan2(lit); // round the glass, from the light
        let bars = (1.0 - 0.9 * bell(turn, 0.07, 0.016)) * (1.0 - 0.8 * bell(r, 0.668, 0.006));
        let pane = smooth(0.585, 0.605, r) * (1.0 - smooth(0.735, 0.752, r)) * (1.0 - smooth(0.37, 0.41, (turn - 0.02).abs()));
        let echo = bell(r, 0.765, 0.013) * smooth(0.90, 0.995, -lit);
        let sheen = 0.007 * smooth(0.60, 0.0, (x + 0.30).hypot(y + 0.44));
        // The coating throws back two faint ghosts of the window, across from it.
        let ghost = glass
            * (0.0050 * (1.0 - smooth(0.085, 0.105, (x - 0.21).hypot(y - 0.35)))
                + 0.0032 * (1.0 - smooth(0.045, 0.058, (x - 0.31).hypot(y - 0.52))));
        let mirrored = glass * (0.060 * pane * bars * (0.30 + 0.70 * smooth(0.60, 0.74, r)) + 0.022 * echo + sheen);
        let steel = metal * (turned * curve + bevels);
        Pixel {
            at: [x, y],
            glass,
            ring: glass * (0.22 + 1.5 * fan * (0.6 + 0.4 * fine)),
            // A lid is a bowl of dark metal: lighter toward the light, darker where it goes under the rim.
            lid: (0.0045 + 0.020 * smooth(-0.5, 0.9, -0.5 * x - 0.866 * y)) * (1.0 - 0.75 * smooth(0.55, GLASS, r)),
            still: [
                mirrored * 0.90 + ghost * 0.8 + steel,
                mirrored + ghost * 0.5 + steel * 1.01,
                mirrored * 1.18 + ghost * 1.9 + steel * 1.07,
            ],
            rim: metal * (0.12 + 0.75 * bell(r, 0.922, 0.024) + 0.5 * bell(r, 0.882, 0.006)) + 0.25 * glass * bell(r, 0.848, 0.030),
            out,
            grain: ((x * 127.1 + y * 311.7).sin() * 43758.547).rem_euclid(1.0) - 0.5,
        }
    }
}

/// Pixels side by side, drawn at once.
struct Pixels {
    to: usize, // where the first one's colours go in the picture
    at: [Lanes; 2],
    glass: Lanes,
    ring: Lanes,
    lid: Lanes,
    still: [Lanes; 3],
    rim: Lanes,
    out: [Lanes; 2],
    grain: Lanes,
}

impl Pixels {
    /// All but the corners, which stay black.
    fn all() -> Vec<Pixels> {
        let together = |i: usize| {
            let pixels: [Pixel; LANES] = from_fn(|lane| Pixel::at(i * LANES + lane));
            let lanes = |of: fn(&Pixel) -> f32| Lanes(from_fn(|lane| of(&pixels[lane])));
            Pixels {
                to: i * LANES * 3,
                at: [lanes(|p| p.at[0]), lanes(|p| p.at[1])],
                glass: lanes(|p| p.glass),
                ring: lanes(|p| p.ring),
                lid: lanes(|p| p.lid),
                still: [lanes(|p| p.still[0]), lanes(|p| p.still[1]), lanes(|p| p.still[2])],
                rim: lanes(|p| p.rim),
                out: [lanes(|p| p.out[0]), lanes(|p| p.out[1])],
                grain: lanes(|p| p.grain),
            }
        };
        let seen = |p: &Pixels| p.glass.any(|x| x > 0.0) || p.still[0].any(|x| x > 0.0);
        (0..SIZE * SIZE / LANES).map(together).filter(seen).collect()
    }
}

/// From light to a screen's value, looked up by the light's root, which keeps the dark end fine.
fn tones() -> [f32; 1024] {
    let tone = |i: usize| {
        let light = 1.0 - (-(i as f32 / 1023.0).powi(2) * 7.8).exp();
        255.0 * if light <= 0.0031308 { light * 12.92 } else { 1.055 * light.powf(1.0 / 2.4) - 0.055 }
    };
    from_fn(tone)
}

/// The aperture at one moment: blades of dark metal, each lying over the next one all the way round. A
/// blade's edge is a circle as wide as their ring; the farther the circles stand from the middle, the
/// smaller the hole they leave.
struct Iris {
    x: [f32; BLADES], // the middles of the circles
    y: [f32; BLADES],
    sheen: [f32; BLADES], // how much light a blade catches
    sharp: f32,           // how fast its edge goes from light to dark
}

impl Iris {
    /// How much of the light within comes through or shines on the metal at a point, and how much metal is there.
    #[inline(always)]
    fn at(&self, x: Lanes, y: Lanes) -> [Lanes; 2] {
        // How far onto each blade.
        let on: [Lanes; BLADES] = from_fn(|k| {
            let (x, y) = (x - self.x[k], y - self.y[k]);
            (x * x + y * y).sqrt() - HOUSING
        });
        let cover = on.map(|on| (on * self.sharp + 0.5).between(0.0, 1.0));
        let (mut light, mut metal, mut hole) = (Lanes::ZERO, Lanes::ZERO, Lanes([1.0; LANES]));
        for k in 0..BLADES {
            let over = (k + BLADES - 1) % BLADES; // the blade that lies over it
            let seen = cover[k] * (1.0 - cover[over]);
            let shade = self.sheen[k] * (0.12 - 9.0 * on[over]).between(0.12, 1.0);
            let edge = (1.0 - on[k] * (self.sharp * 0.45)).between(0.0, 1.0);
            hole = hole - seen;
            metal += seen * shade;
            light += seen * (0.05 + 0.34 * shade + 0.95 * edge * edge);
        }
        [hole + light, metal]
    }
}

/// The eye at one moment.
struct Eye {
    claude: Claude,
    mood: Mood,
    beat: f32, // 0-1 through a breath or a heartbeat
    turn: f32, // 0-1 round the rim
    wave: f32, // 0-1 from one wave to the next
    time: f64,
    chance: Chance,
    face: usize,   // which of the faces for what Claude does
    stay: f32,     // seconds left of this face
    aim: [f32; 3], // of its glance: across, down, and how far away
    hold: f32,     // seconds left of that
    blink: f32,    // seconds to the next one; below 0 it is in it
    shut: f32,     // how far the blink has the lids closed
    top: Spring,
    bottom: Spring,
    tilt: Spring,
    wide: Spring,
    gaze: [Spring; 3],
    focus: Spring, // of the lens, which goes after how far away the gaze is
}

impl Eye {
    /// It opens from the dark.
    fn closed(chance: u32) -> Eye {
        let shut = Spring { at: 0.5, speed: 0.0 };
        Eye {
            claude: Claude::Quiet,
            mood: Mood { glow: 0.0, ..Mood::of(Claude::Quiet) },
            beat: 0.0,
            turn: 0.0,
            wave: 0.0,
            time: 0.0,
            chance: Chance(chance | 1),
            face: 0,
            stay: 5.0,
            aim: [0.0; 3],
            hold: 1.5,
            blink: 2.0,
            shut: 0.0,
            top: shut,
            bottom: shut,
            tilt: Spring::default(),
            wide: Spring { at: 0.5, speed: 0.0 },
            gaze: [Spring::default(); 3],
            focus: Spring::default(),
        }
    }

    fn step(&mut self, claude: Claude) {
        self.mood.follow(Mood::of(claude), 1.0 - (-STEP * 3.5).exp());
        self.beat = (self.beat + self.mood.pace * STEP).fract();
        self.turn = (self.turn + STEP / 2.8).fract();
        self.wave = (self.wave + STEP / 1.5).fract();
        self.time += STEP as f64;

        self.stay -= STEP;
        let news = claude != self.claude;
        if news || self.stay < 0.0 {
            let all = faces(claude).len();
            let another = (self.face + self.chance.between(1.0, all as f32) as usize) % all;
            self.face = if news { 0 } else { another };
            self.claude = claude;
            self.stay = self.chance.between(3.5, 7.0);
            self.hold = 0.0;
            self.blink = self.blink.min(0.0); // faces change behind a blink
        }

        let face = faces(claude)[self.face];
        self.hold -= STEP;
        if self.hold < 0.0 {
            if face.reads {
                self.aim[0] += 0.28;
                self.hold = 0.20;
                if self.aim[0].abs() > 0.75 {
                    self.aim = [-0.72, if self.aim[1] > 0.4 { -0.35 } else { self.aim[1] + 0.2 }, self.elsewhere(0.6)];
                    self.hold = 0.36;
                }
            } else {
                let (way, far) = (self.chance.between(0.0, TAU), self.chance.between(0.0, 1.0).sqrt() * face.roam);
                self.aim = [face.look[0] + far * way.cos(), face.look[1] + far * way.sin(), self.elsewhere(0.45 + face.roam)];
                self.hold = self.chance.between(0.5, 2.4);
            }
        }

        self.blink -= STEP;
        let through = -self.blink / (0.24 + 0.5 * face.top); // the sleepier, the slower
        if through >= 1.0 {
            self.blink = if self.chance.between(0.0, 1.0) < 0.2 { 0.08 } else { self.chance.between(1.8, 5.5) };
        }
        self.shut = smooth(0.0, 0.38, through) * (1.0 - smooth(0.48, 1.0, through));

        // The upper lid goes along when it looks up or down.
        self.top.step(face.top + 0.09 * self.aim[1], 13.0, 1.7);
        self.bottom.step(face.bottom, 13.0, 1.7);
        self.tilt.step(face.tilt, 9.0, 1.7);
        for ((gaze, aim), haste) in self.gaze.iter_mut().zip(self.aim).zip([24.0, 24.0, 12.0]) {
            gaze.step(aim, haste, 1.7);
        }
        self.focus.step(self.gaze[2].at, face.haste, 0.7); // too far, back, settled
        let unrest = 0.030 * self.sway(1.9, 0.0) + 0.022 * self.sway(3.3, 1.1) + 0.030 * self.sway(0.7, 2.0);
        let light = self.glow() * (1.0 - self.shut);
        self.wide.step(face.wide + 0.28 * (0.45 - light) + unrest, 0.8 * face.haste, 1.7);
    }

    /// Farther away than it looks now if that is near, and nearer if it is far.
    fn elsewhere(&mut self, much: f32) -> f32 {
        -self.aim[2].signum() * self.chance.between(0.2, 0.7) * much.min(1.0)
    }

    fn sway(&self, pace: f64, from: f64) -> f32 {
        (self.time * pace + from).sin() as f32
    }

    fn heart(&self) -> f32 {
        bell(self.beat, 0.14, 0.055) + 0.65 * bell(self.beat, 0.34, 0.075)
    }

    fn glow(&self) -> f32 {
        let m = &self.mood;
        m.glow * (1.0 + m.breath * (self.beat * TAU).sin() + m.heart * (1.3 * self.heart() - 0.25))
    }

    /// From 0, sharp, to about 1.
    fn blur(&self) -> f32 {
        1.4 * ((self.focus.at - self.gaze[2].at).hypot(0.1) - 0.1)
    }

    /// How near the inner lenses stand: they move to focus.
    fn zoom(&self) -> f32 {
        1.0 + 0.07 * self.focus.at
    }

    fn iris(&self) -> Iris {
        let hole = 0.055 + 0.160 * self.wide.at - 0.016 * self.focus.at;
        let far = HOUSING - hole;
        // The blades turn as they close.
        let ways: [_; BLADES] = from_fn(|k| (k as f32 / BLADES as f32 * TAU + 4.0 * far).sin_cos());
        Iris {
            x: ways.map(|(_, cos)| far * cos),
            y: ways.map(|(sin, _)| far * sin),
            // A blade lies across from its circle's middle; the light is up and to the left.
            sheen: ways.map(|(sin, cos)| 0.35 + 0.65 * (0.5 + 0.25 * cos + 0.433 * sin).powi(2)),
            sharp: SIZE as f32 / 2.0 / (1.3 + 7.0 * self.blur()),
        }
    }

    fn color(&self) -> [f32; 3] {
        [1.0, 0.014 + 0.30 * self.mood.amber, 0.006 + 0.008 * self.mood.amber]
    }

    /// The light of the lens from its middle outward, which is the same all round, and last that of the
    /// lenses' edges, which is not.
    fn spoke(&self) -> [[f32; 4]; SPOKE] {
        let m = &self.mood;
        let (glow, zoom, blur) = (self.glow(), self.zoom(), self.blur());
        let color = self.color();
        let hot = [1.0, 0.46 + 0.30 * m.amber, 0.10 + 0.14 * m.amber];
        let light = |i: usize| {
            let from = i as f32 / (SPOKE - 1) as f32 * REACH;
            // The inner lenses move, the outer ones stay.
            let r = from / (zoom + (1.0 - zoom) * smooth(0.28, 0.80, from));
            // Three waves on their way at once, which fade as they widen.
            let waves: f32 = (0..3)
                .map(|n| (n as f32 + self.wave) / 3.0)
                .map(|on| bell(r, 0.10 + 0.78 * on, 0.035 + 0.045 * on) * smooth(0.0, 0.12, on) * (1.0 - on).powf(1.3))
                .sum::<f32>()
                * m.waves;
            // The edges of the lenses, one behind the other, light up as a wave passes.
            let edges = 0.30 * bell(r, 0.795, 0.006) + 0.34 * bell(r, 0.625, 0.005) + 0.42 * bell(r, 0.455, 0.0045) + 0.45 * bell(r, 0.265, 0.004);
            let body = 0.66 * bell(r, 0.0, 0.165) + 0.34 * bell(r, 0.0, 0.33) + 0.085 * bell(r, 0.0, 0.62);
            // Each lens is a little darker toward the next one, so the barrel has steps.
            let steps = 1.0 - 0.16 * smooth(0.262, 0.270, r) + 0.10 * smooth(0.36, 0.455, r) - 0.20 * smooth(0.452, 0.460, r)
                + 0.12 * smooth(0.52, 0.625, r)
                - 0.24 * smooth(0.622, 0.630, r);
            let own = glow * body * steps + waves * 0.27;
            let core = glow * (3.4 / (1.0 + 1.6 * blur) * bell(r, 0.0, 0.036 + 0.040 * blur) + 0.85 * bell(r, 0.0, 0.080 + 0.040 * blur));
            let lens = |c: usize| 0.0012 * (1.0 - r).max(0.0) + own * color[c] + core * hot[c];
            [lens(0), lens(1), lens(2), edges * (glow + 3.2 * waves)]
        };
        from_fn(light)
    }

    fn draw(&self, pixels: &[Pixels], tones: &[f32; 1024], picture: &mut [u8]) {
        let m = &self.mood;
        // It is never quite still.
        let drift = [self.sway(0.31, 0.0) + self.sway(0.83, 1.7), self.sway(0.23, 0.6) + self.sway(0.71, 0.0)];
        let gaze = [0, 1].map(|i| 0.23 * self.gaze[i].at + 0.006 * drift[i]);
        let spoke = self.spoke();
        let shines = |x: Lanes, y: Lanes| -> [Lanes; 4] {
            let from = (x * x + y * y).sqrt() * ((SPOKE - 1) as f32 / REACH);
            let light = from.0.map(|from| spoke[(from as usize).min(SPOKE - 1)]);
            from_fn(|c| Lanes(light.map(|light| light[c])))
        };
        let (iris, zoom) = (self.iris(), self.zoom());
        let color = self.color();
        let (sin, cos) = (self.turn * TAU).sin_cos();
        let (tilt_sin, tilt_cos) = self.tilt.at.sin_cos();
        // A lid's edge is a circle round the dome, seen from the front: from 1, open, to -1, all the way over.
        let edge = |lid: f32, closed: f32| 1.0 - 2.0 * (lid + (closed - lid) * self.shut).clamp(0.0, 1.0);
        let (top, bottom) = (edge(self.top.at, 0.69), edge(self.bottom.at, 0.35));
        let rim = m.rim * (1.0 + 1.6 * m.heart * bell(self.beat, 0.16, 0.10));
        for p in pixels {
            let [x, y] = p.at;
            let mut lens = [Lanes::ZERO; 3];
            let mut own = Lanes::ZERO;
            if p.glass.any(|glass| glass > 0.0) {
                let (u, v) = (x * tilt_cos + y * tilt_sin, y * tilt_cos - x * tilt_sin);
                let high = (GLASS * GLASS - u * u).at_least(0.0).sqrt();
                let open = (v + top * high).lower(bottom * high - v); // how far from the nearest lid; below 0, on it
                let seen = (open * 130.0 + 0.5).between(0.0, 1.0);
                if seen.any(|seen| seen > 0.0) {
                    // What lies deeper moves more: the middle by all of the gaze, the outermost edge by none.
                    let near = (1.0 - (x * x + y * y) * (1.0 / (GLASS * GLASS))).at_least(0.0);
                    let (x, y) = (x - gaze[0] * near, y - gaze[1] * near);
                    let mut l = shines(x, y);
                    let within = (HOUSING - (x * x + y * y).sqrt() * (1.0 / zoom)) * (SIZE as f32 / 2.0);
                    if within.any(|within| within > 0.0) {
                        let [light, metal] = iris.at(x * (1.0 / zoom), y * (1.0 / zoom));
                        // The light lies deeper still than the blades.
                        let deep = shines(x - 0.10 * gaze[0], y - 0.10 * gaze[1]);
                        let blades = within.between(0.0, 1.0);
                        for c in 0..3 {
                            l[c] += (deep[c] * light + 0.016 * metal - l[c]) * blades;
                        }
                    }
                    // A lid's shadow falls just inside its edge.
                    let clear = p.glass * seen * (0.55 + 5.0 * open).between(0.0, 1.0);
                    lens = from_fn(|c| l[c] * clear);
                    own = p.ring * l[3] * seen;
                }
                if seen.any(|seen| seen < 1.0) {
                    // The lid: a groove along it, a bright edge, and the eye's light on it close by.
                    let groove = ((open + 0.105).map(f32::abs) * 110.0).between(0.25, 1.0);
                    let close = (1.0 + open * 5.0).between(0.0, 1.0);
                    let line = close.power(48);
                    let toward = (1.0 - 1.25 * (u - gaze[0]) * (u - gaze[0])).at_least(0.0);
                    let cover = p.glass * (1.0 - seen);
                    let steel = cover * (p.lid * groove + 0.030 * line);
                    lens = lens.map(|l| l + steel);
                    own += cover * m.glow * toward * (0.050 * close * close * groove + 0.42 * line);
                }
            }
            if p.rim.any(|rim| rim > 0.001) {
                // A comet: sharp in front, with a tail.
                let ahead = (p.out[0] * cos + p.out[1] * sin).at_least(0.0);
                let (tail, tip) = (ahead.power(5), ahead.power(60));
                let side = p.out[1] * cos - p.out[0] * sin; // below 0 behind it
                let comet = Lanes(from_fn(|i| if side.0[i] < 0.0 { tail.0[i] } else { tip.0[i] }));
                own += p.rim * (rim + 1.1 * m.sweep * comet);
            }
            let to = &mut picture[p.to..p.to + LANES * 3];
            for c in 0..3 {
                let light = p.still[c] + lens[c] + own * color[c];
                let tone = ((light * (1.0 / 6.0)).sqrt() * 1023.0).0.map(|root| tones[(root as usize).min(1023)]);
                let value = Lanes(tone) + p.grain + 0.5;
                for i in 0..LANES {
                    to[i * 3 + c] = value.0[i] as u8;
                }
            }
        }
    }
}

fn jpeg(picture: &[u8]) -> Vec<u8> {
    let mut jpeg = Vec::with_capacity(40_000);
    let mut encoder = Encoder::new(&mut jpeg, 90);
    encoder.set_sampling_factor(SamplingFactor::R_4_2_0);
    encoder.encode(picture, SIZE as u16, SIZE as u16, ColorType::Rgb).expect("the picture has the size it says");
    jpeg
}

/// Draws the eye until nobody looks, as fast as the player takes the pictures.
pub fn run(frames: SyncSender<Vec<u8>>) {
    let pixels = Pixels::all();
    let tones = tones();
    let mut picture = vec![0; SIZE * SIZE * 3];
    let mut eye = Eye::closed(RandomState::new().hash_one(0) as u32);
    let mut claude = Claude::Quiet;
    for frame in 0u32.. {
        if frame % (FPS / 2) == 0 {
            claude = pc::claude();
        }
        eye.step(claude);
        eye.draw(&pixels, &tones, &mut picture);
        if frames.send(jpeg(&picture)).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// Films the eye through everything Claude does, 15 seconds each, to look at: eye.mjpeg in EYE_FILM's folder.
    #[test]
    fn film() {
        let pixels = Pixels::all();
        let (tones, mut picture, mut eye) = (tones(), vec![0; SIZE * SIZE * 3], Eye::closed(20_011));
        let mut film = Vec::new();
        let (mut drawing, mut coding) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
        for claude in [Claude::Quiet, Claude::Working, Claude::Done, Claude::NeedsYou] {
            for _ in 0..15 * FPS {
                let start = Instant::now();
                eye.step(claude);
                eye.draw(&pixels, &tones, &mut picture);
                drawing += start.elapsed();
                let start = Instant::now();
                film.extend(jpeg(&picture));
                coding += start.elapsed();
            }
        }
        println!("a frame takes {:?} to draw and {:?} to code, {} KB", drawing / (60 * FPS), coding / (60 * FPS), film.len() / (60 * FPS as usize) / 1024);
        std::fs::write(std::path::Path::new(&std::env::var("EYE_FILM").unwrap()).join("eye.mjpeg"), film).unwrap();
    }

    /// Draws the program's icon, wide open, and once more with less in it for small sizes: raw RGB in EYE_FILM's folder.
    #[test]
    fn icon() {
        let pixels = Pixels::all();
        for (name, glow, wide) in [("icon-large", 1.5, 0.8), ("icon-small", 2.6, 1.1)] {
            let mut eye = Eye::closed(1);
            eye.mood.glow = glow;
            eye.wide.at = wide;
            (eye.top.at, eye.bottom.at) = (0.0, 0.0);
            let mut picture = vec![0; SIZE * SIZE * 3];
            eye.draw(&pixels, &tones(), &mut picture);
            std::fs::write(std::path::Path::new(&std::env::var("EYE_FILM").unwrap()).join(name), picture).unwrap();
        }
    }
}
