//! A round vessel of glass with a liquid in it, in which the CPU and the GPU take turns: as full as it is busy, as
//! warm in colour as it is hot. The look is that of Meniscus, whose readings it shows, but drawn without the GPU.
//!
//! It runs all day beside everything else, so it does as little as it can. Soft things (the light in the water behind,
//! and the liquid's own) are worked out for one pixel in sixteen and spread out from there, and the water, which drifts
//! slowly, only five times a second, with the pictures between gliding from one to the next. Only edges are drawn pixel
//! by pixel.

use crate::{
    eye::{STEP, bell, smooth},
    lanes::{LANES, Lanes},
    letters::Letters,
    meniscus::{Meniscus, Part},
    picture::{Jpeg, Pixel, SIZE, put},
};
use std::{array::from_fn, f32::consts::TAU, ops::Range, sync::mpsc::SyncSender};

const UNIT: f32 = 1.5; // pixels, as in all lengths below that say units
const CELL: usize = 4; // pixels
const DOWN: usize = SIZE / CELL + 1; // cells
const ACROSS: usize = 128; // cells, of which the last few are only there to fill the lanes
const SPAN: usize = ACROSS / LANES;
const PATCH: usize = 8; // pixels: the cells that the water is worked out in, which are larger
const LOW: usize = SIZE / PATCH + 1;
const WIDE: usize = 64;
const PIECE: usize = WIDE / LANES;
const BLOCKS: usize = SIZE / LANES; // of pixels side by side, in a row
const GLIDE: usize = 6; // pictures from one state of the water to the next
const MIDDLE: f32 = SIZE as f32 / 2.0;
const EDGE: f32 = 3.0 * UNIT; // from the screen's edge to the glass
const WALL: f32 = 6.0 * UNIT;
const LEFT: f32 = EDGE + WALL; // where the liquid begins, and so its top at the highest and its right
const WITHIN: f32 = SIZE as f32 - 2.0 * LEFT;
const LIGHT: [f32; 2] = [-0.42, -0.74]; // where it comes from
const SMOKE: [f32; 3] = [0.0065, 0.0082, 0.0116]; // the glass's own colour
const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];
const INK: [f32; 3] = [242.0, 245.0, 250.0];
const TURN: f32 = 8.0; // seconds for each of the two
const GOING: f32 = 0.35;

type Color = [Lanes; 3];

fn mix(from: Lanes, to: Lanes, share: Lanes) -> Lanes {
    from + (to - from) * share
}

fn luma(c: &Color) -> Lanes {
    c[0] * LUMA[0] + c[1] * LUMA[1] + c[2] * LUMA[2]
}

/// How much light is left when none may be brighter than `cap`, which it nears smoothly.
fn capped(c: &Color, cap: f32) -> Lanes {
    let light = luma(c).at_least(1e-5);
    cap * (1.0 - (light * (1.0 / cap)).fade()) / light
}

fn linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// From light to a screen's value, 0 to 255, to a third of a step.
#[inline(always)]
fn tone(light: Lanes) -> Lanes {
    let light = light.between(0.0, 1.0);
    let a = light.sqrt();
    let b = a.sqrt();
    let bright = a * 168.811 + b * 174.451 - b.sqrt() * 82.514 - light * 5.748;
    Lanes(from_fn(|i| if light.0[i] < 0.003_130_8 { light.0[i] * 3294.6 } else { bright.0[i] }))
}

/// The liquid's colour, linear, from cool at 0 to hot at 1.
fn warmth(heat: f32) -> [f32; 3] {
    const STOPS: [[f32; 3]; 6] =
        [[0.03, 0.58, 0.96], [0.20, 0.46, 1.00], [0.45, 0.36, 1.00], [0.88, 0.30, 0.62], [1.00, 0.44, 0.16], [1.00, 0.17, 0.11]];
    let at = heat * (STOPS.len() - 1) as f32;
    let i = (at as usize).min(STOPS.len() - 2);
    from_fn(|c| linear(STOPS[i][c] + (STOPS[i + 1][c] - STOPS[i][c]) * (at - i as f32)))
}

/// Eases out from 0 at `start` to 1.
fn rise(time: f32, start: f32, length: f32) -> f32 {
    1.0 - (1.0 - ((time - start) / length).clamp(0.0, 1.0)).powi(3)
}

// --- Glass ---------------------------------------------------------------------------------------------------

/// A piece of glass with round ends and an edge that curves like a squircle.
struct Glass {
    middle: [f32; 2],
    half: [f32; 2],
    bevel: f32,
    bend: f32, // how thick it is
}

/// What a place on it does to the light.
#[derive(Clone, Copy)]
struct Lens {
    inside: f32,    // pixels from the edge; below 0, outside
    height: f32,    // 0 at the edge to 1 on the flat
    flat: f32,      // the same, eased
    sees: [f32; 2], // the place behind it that shows there
    shine: f32,     // on the rim and the curve
    mirror: f32,    // how much it mirrors what is around it
}

impl Glass {
    /// How far inside, and the way out.
    fn edge(&self, p: [f32; 2]) -> (f32, [f32; 2]) {
        let round = self.half[0].min(self.half[1]);
        let from: [f32; 2] = from_fn(|i| p[i] - self.middle[i]);
        let q: [f32; 2] = from_fn(|i| (from[i].abs() - self.half[i] + round).max(0.0));
        let far = q[0].hypot(q[1]).max(1e-4);
        (round - far, from_fn(|i| q[i] / far * from[i].signum()))
    }

    fn lens(&self, p: [f32; 2]) -> Lens {
        let (inside, out) = self.edge(p);
        let u = 1.0 - (inside / self.bevel).clamp(0.0, 1.0);
        let height = (1.0 - u.powi(4)).powf(0.25);
        let slope = u.powi(3) * (1.0 - u.powi(4)).max(0.03).powf(-0.75);
        let long = slope.hypot(1.0);
        let n = [out[0] * slope / long, out[1] * slope / long, 1.0 / long];
        // Snell's law, for a look straight down.
        let thin = 1.0 / 1.5;
        let k = thin * -n[2] + (1.0 - thin * thin * (1.0 - n[2] * n[2])).sqrt();
        let deep = (thin + k * n[2]).max(0.2);
        let far = (height * self.bevel + self.bevel * 0.6) * self.bend;

        let reach = 40.0 * UNIT;
        let across: [f32; 2] = from_fn(|i| (p[i] - self.middle[i]) / (self.half[i] + reach));
        let strength = LIGHT[0].hypot(LIGHT[1]);
        let toward = |v: [f32; 2]| (v[0] * LIGHT[0] + v[1] * LIGHT[1]) / strength;
        let (lit, side) = (toward(out), toward(across) * 0.8);
        let (near, away) = (smooth(-0.55, 1.05, side), smooth(-0.55, 1.05, -side));
        let rim = smooth(-1.9 * UNIT, -0.4 * UNIT, -inside);
        let flat = smooth(0.0, 1.0, 1.0 - u);
        // The highlight on the lit side, and the light that has gone through and leaves on the far one.
        let glint = |way: f32, sharp: i32| {
            let h = [LIGHT[0] * way, LIGHT[1] * way, 2.05];
            let long = (h[0] * h[0] + h[1] * h[1] + h[2] * h[2]).sqrt();
            ((n[0] * h[0] + n[1] * h[1] + n[2] * h[2]) / long).max(0.0).powi(sharp)
        };
        let glints = (glint(1.0, 90) * 2.20 * near * near + glint(-1.0, 70) * 0.60 * away * away) * (1.0 - flat);
        Lens {
            inside,
            height,
            flat,
            sees: from_fn(|i| p[i] - k * n[i] / deep * far),
            shine: rim * (0.05 + 0.95 * lit.max(0.0).powi(2) * near + 0.34 * (-lit).max(0.0).powi(2) * away) + glints,
            mirror: (1.0 - n[2]).powi(3),
        }
    }
}

// --- The water behind and the light in it --------------------------------------------------------------------

/// One value for each patch.
type Patches = [f32; LOW * WIDE];

/// A place between four patches.
struct Place {
    first: [u16; LANES],
    right: Lanes,
    below: Lanes,
}

impl Place {
    /// From places in pixels.
    fn new(places: [[f32; 2]; LANES]) -> Place {
        let places = places.map(|place| place.map(|at| (at / PATCH as f32).clamp(0.0, (LOW - 2) as f32 + 0.999)));
        Place {
            first: places.map(|[x, y]| (y as usize * WIDE + x as usize) as u16),
            right: Lanes(places.map(|[x, _]| x.fract())),
            below: Lanes(places.map(|[_, y]| y.fract())),
        }
    }

    #[inline(always)]
    fn see(&self, patches: &Patches) -> Lanes {
        let there = |more: usize| Lanes(self.first.map(|first| patches[usize::from(first) + more]));
        mix(mix(there(0), there(1), self.right), mix(there(WIDE), there(WIDE + 1), self.right), self.below)
    }
}

/// Light through moving water. The surface is a sum of waves; it throws each ray sideways, and where
/// neighbouring rays cross, light gathers in bright threads.
struct Caustic {
    scale: f32, // patches to the water's lengths
    from: f32,
    turned: bool,
    pace: f64,
    throws: f32,
}

const CAUSTICS: [Caustic; 3] = [
    // Two depths of water behind the glass: broad threads, and fainter fine ones drifting the other way.
    Caustic { scale: PATCH as f32 / (92.0 * UNIT), from: 0.0, turned: false, pace: 0.55, throws: 0.62 },
    Caustic { scale: 1.9 * PATCH as f32 / (92.0 * UNIT), from: 7.3, turned: true, pace: -0.44, throws: 0.50 },
    // And the liquid's own.
    Caustic { scale: PATCH as f32 / (44.0 * UNIT), from: 0.0, turned: false, pace: 1.3, throws: 0.55 },
];

impl Caustic {
    fn draw(&self, time: f64) -> Patches {
        const WAVES: [[f32; 4]; 8] = [
            [1.00, 0.35, 0.62, 0.0],
            [-0.62, 1.05, 0.71, 1.7],
            [0.28, -1.62, 0.93, 4.1],
            [1.85, 0.94, 1.08, 2.3],
            [-2.10, 0.72, 1.17, 5.2],
            [1.22, 2.41, 1.31, 0.9],
            [-2.93, -1.71, 1.52, 3.6],
            [0.41, 3.62, 1.63, 2.9],
        ];
        let throws = self.throws;
        let waves = WAVES.map(|[x, y, pace, from]| {
            let turns = (time * self.pace * f64::from(pace) + f64::from(from)) / std::f64::consts::TAU;
            ([x, y], [x / TAU, y / TAU], turns.rem_euclid(1.0) as f32, throws / (1.0 + x * x + y * y))
        });
        let mut folds = [Lanes::ZERO; LOW * PIECE];
        for (i, fold) in folds.iter_mut().enumerate() {
            let x = Lanes(from_fn(|lane| (i % PIECE * LANES + lane) as f32)) * self.scale + self.from;
            let y = Lanes([(i / PIECE) as f32 * self.scale + self.from; LANES]);
            let p = if self.turned { [y, x] } else { [x, y] };
            // The place on the surface whose ray lands here.
            let mut q = p;
            for _ in 0..3 {
                let mut thrown = [Lanes::ZERO; 2];
                for (k, turns, from, much) in &waves {
                    let slope = (q[0] * turns[0] + q[1] * turns[1] + (from + 0.25)).turned() * *much;
                    thrown[0] += slope * k[0];
                    thrown[1] += slope * k[1];
                }
                q = from_fn(|i| q[i] * 0.3 + (p[i] - thrown[i]) * 0.7);
            }
            let mut bend = [Lanes([1.0; LANES]), Lanes::ZERO, Lanes([1.0; LANES])];
            for (k, turns, from, much) in &waves {
                let height = (q[0] * turns[0] + q[1] * turns[1] + *from).turned() * -*much;
                bend[0] += height * (k[0] * k[0]);
                bend[1] += height * (k[0] * k[1]);
                bend[2] += height * (k[1] * k[1]);
            }
            *fold = bend[0] * bend[2] - bend[1] * bend[1];
        }
        // Threads thinner than a patch widen to one, or they break up into dots.
        let mut light = [0.0; LOW * WIDE];
        for (i, to) in light.as_chunks_mut().0.iter_mut().enumerate() {
            let fold = folds[i];
            let beside = Lanes(from_fn(|lane| fold.0[lane ^ 1]));
            let above = folds[if i < PIECE { i + PIECE } else { i - PIECE }];
            let wide = (fold - beside).map(f32::abs) + (fold - above).map(f32::abs);
            *to = (1.0 / (fold.map(f32::abs) + 0.15 + 0.35 * wide)).0;
        }
        light
    }
}

/// Each value becomes the mean of those around it, along lines of patches `step` apart.
fn blur(values: &mut Patches, step: usize, apart: usize) {
    const REACH: usize = 3;
    let mut old = [0.0; LOW];
    for first in (0..LOW).map(|i| i * apart) {
        for i in 0..LOW {
            old[i] = values[first + i * step];
        }
        let mut sum: f32 = old[0] * REACH as f32 + old[..=REACH].iter().sum::<f32>();
        for i in 0..LOW {
            values[first + i * step] = sum / (2 * REACH + 1) as f32;
            sum += old[(i + REACH + 1).min(LOW - 1)] - old[i.saturating_sub(REACH)];
        }
    }
}

// --- The liquid ----------------------------------------------------------------------------------------------

const COLUMNS: usize = 64;

/// A level that follows its reading like a spring, and waves on the surface, so a jump sloshes and settles.
struct Liquid {
    level: f32,
    rate: f32,
    height: [f32; COLUMNS], // units above the level
    speed: [f32; COLUMNS],
    inflow: [f32; COLUMNS], // how much of what flows in comes up there
}

impl Liquid {
    fn new() -> Liquid {
        let inflow = from_fn(|i| 1700.0 * bell(i as f32 / (COLUMNS - 1) as f32, 0.28, 0.2));
        Liquid { level: 0.0, rate: 0.0, height: [0.0; COLUMNS], speed: [0.0; COLUMNS], inflow }
    }

    fn step(&mut self, to: f32) {
        const PARTS: usize = 16; // as fast as the waves are, fewer would blow up
        const SPRING: f32 = 9.0;
        let step = STEP / PARTS as f32;
        for _ in 0..PARTS {
            self.rate += (SPRING * SPRING * (to - self.level) - 2.0 * 0.62 * SPRING * self.rate) * step;
            self.level += self.rate * step;
            let around = |of: &[f32; COLUMNS]| -> [f32; COLUMNS] {
                let mut wide = [0.0; COLUMNS + 2]; // the walls mirror the surface
                wide[1..=COLUMNS].copy_from_slice(of);
                (wide[0], wide[COLUMNS + 1]) = (of[0], of[COLUMNS - 1]);
                from_fn(|i| wide[i] - 2.0 * wide[i + 1] + wide[i + 2])
            };
            let (pull, smoothing) = (around(&self.height), around(&self.speed));
            for i in 0..COLUMNS {
                let force = 21_000.0 * pull[i] + 60.0 * smoothing[i] - 2.1 * self.speed[i] + self.inflow[i] * self.rate;
                self.speed[i] += force * step;
                self.height[i] = (self.height[i] + self.speed[i] * step).clamp(-26.0, 26.0);
            }
            // Waves move liquid about; they don't make any.
            let mean = self.height.iter().sum::<f32>() / COLUMNS as f32;
            self.height.iter_mut().for_each(|height| *height -= mean);
        }
    }

    /// The surface's height at x, 0 to 1, and its slope from one column to the next.
    fn wave(&self, x: f32) -> [f32; 2] {
        let from = x.clamp(0.0, 1.0) * (COLUMNS - 1) as f32;
        let (i, t) = (from as usize, from.fract());
        let [a, b, c, e] = from_fn(|k| self.height[(i + k).saturating_sub(1).min(COLUMNS - 1)]);
        let k = [0.5 * (c - a), a - 2.5 * b + 2.0 * c - 0.5 * e, 0.5 * (e - a) + 1.5 * (b - c)];
        [b + t * (k[0] + t * (k[1] + t * k[2])), k[0] + t * (2.0 * k[1] + 3.0 * k[2] * t)]
    }

    /// It climbs at the wall, which gives Meniscus its name.
    fn surface(&self) -> Surface {
        let level = LEFT + WITHIN - self.level.clamp(0.0, 1.0) * (WITHIN - 14.0 * UNIT);
        from_fn(|x| {
            let from = x as f32 + 0.5 - LEFT;
            let along = from / WITHIN;
            let climb = 7.0 * (-from.min(WITHIN - from).max(0.0) / UNIT / 7.0).exp();
            let [wave, slope] = self.wave(along);
            let round = 1.0 - (along * 2.0 - 1.0).abs().powi(6);
            let back = self.wave(1.0 - along)[0] * 0.6 + climb * 0.4 + 13.0 * round;
            [level - (wave + climb) * UNIT, level - back * UNIT, slope]
        })
    }
}

/// For each column of pixels, where the front of the liquid's top is and where its back, and the front's slope.
type Surface = [[f32; 3]; SIZE];

// --- What never changes --------------------------------------------------------------------------------------

/// Cells side by side.
struct Soft {
    to: usize,
    y: Lanes,    // pixels
    sees: Place, // what shows there through the empty glass
    sunk: Place, // and through the liquid
    flat: Lanes,
    cool: Color,    // the light behind
    far: Lanes,     // from the middle, squared, as a share of the screen
    carried: Lanes, // the light that the wall carries round
    deep: Lanes,    // 0 at the wall to 1 away from it
}

/// A row of pixels. In its middle the glass is flat: nothing shines there, and there is no wall.
struct Row {
    flat: Range<usize>, // blocks
    edge: Vec<Edge>,
}

/// Pixels side by side.
struct Edge {
    block: usize,
    cover: Lanes,  // how much of the glass is there
    within: Lanes, // how much of the liquid's room
    wall: Lanes,   // how much of the liquid's colour the wall holds there
    shine: Color,
    mirror: Lanes,
}

fn lanes<T>(all: &[T; LANES], of: impl Fn(&T) -> f32) -> Lanes {
    Lanes(from_fn(|lane| of(&all[lane])))
}

/// The light behind, where nothing is warm.
fn cool(p: [f32; 2]) -> [f32; 3] {
    let pool = |x: f32, y: f32, size: f32| (-((p[0] / SIZE as f32 - x).powi(2) + (p[1] / SIZE as f32 - y).powi(2)) / (size * size)).exp();
    let (left, right, low) = (pool(0.16, 0.22, 0.55), pool(0.80, 0.16, 0.60), pool(0.52, 0.98, 0.50));
    [
        0.004 + 0.012 * right + 0.006 * low,
        0.022 + 0.150 * left + 0.075 * right + 0.120 * low,
        0.034 + 0.170 * left + 0.250 * right + 0.105 * low,
    ]
}

const VESSEL: Glass = Glass { middle: [MIDDLE; 2], half: [MIDDLE - EDGE; 2], bevel: 24.0 * UNIT, bend: 1.15 };

fn soft() -> Vec<Soft> {
    let together = |i: usize| {
        let all: [([f32; 2], Lens); LANES] = from_fn(|lane| {
            let p = [((i % SPAN * LANES + lane) * CELL) as f32, (i / SPAN * CELL) as f32];
            (p, VESSEL.lens(p))
        });
        Soft {
            to: i,
            y: lanes(&all, |(p, _)| p[1]),
            sees: Place::new(all.map(|(_, l)| l.sees)),
            sunk: Place::new(all.map(|(p, _)| [p[0] + (0.5 - (p[0] - LEFT) / WITHIN) * 46.0 * UNIT, p[1] - 10.0 * UNIT])),
            flat: lanes(&all, |(_, l)| l.flat),
            cool: from_fn(|c| lanes(&all, |(p, _)| cool(*p)[c])),
            far: lanes(&all, |(p, _)| ((p[0] - MIDDLE).powi(2) + (p[1] - MIDDLE).powi(2)) / (SIZE * SIZE) as f32),
            carried: lanes(&all, |(_, l)| 0.36 * ((WALL - l.inside).min(0.0) / (12.0 * UNIT)).exp()),
            deep: lanes(&all, |(_, l)| smooth(2.0 * UNIT, 26.0 * UNIT, l.inside - WALL)),
        }
    };
    // Two cells more than the glass, for the pixels between.
    let seen = |cells: &Soft| cells.far.any(|far| far.sqrt() * (SIZE as f32) < MIDDLE + 2.0 * CELL as f32);
    (0..DOWN * SPAN).map(together).filter(seen).collect()
}

fn rows() -> Vec<Row> {
    let edge = |block: usize, y: usize| {
        let all: [([f32; 2], Lens); LANES] = from_fn(|lane| {
            let p = [(block * LANES + lane) as f32 + 0.5, y as f32 + 0.5];
            (p, VESSEL.lens(p))
        });
        let within = |l: &Lens| (l.inside - WALL + 0.5).clamp(0.0, 1.0);
        // The shine takes a little of the colour that is around it.
        let shine = |c: usize| {
            lanes(&all, |(p, l)| {
                let around = cool(*p);
                let light: f32 = (0..3).map(|c| around[c] * LUMA[c]).sum();
                l.shine * (0.65 + 0.35 * around[c] / light)
            })
        };
        Edge {
            block,
            cover: lanes(&all, |(_, l)| (l.inside + 0.5).clamp(0.0, 1.0)),
            within: lanes(&all, |(_, l)| within(l)),
            wall: lanes(&all, |(_, l)| 0.30 * (1.0 - within(l)) * l.height),
            shine: from_fn(shine),
            mirror: lanes(&all, |(_, l)| l.mirror),
        }
    };
    let row = |y: usize| {
        let ends = |block: usize| [block * LANES, block * LANES + LANES - 1].map(|x| VESSEL.lens([x as f32 + 0.5, y as f32 + 0.5]).flat);
        let first = (0..BLOCKS / 2).find(|&block| ends(block) == [1.0; 2]).unwrap_or(BLOCKS / 2);
        let flat = first..BLOCKS - first;
        let edge = (0..BLOCKS).filter(|block| !flat.contains(block)).map(|block| edge(block, y));
        Row { edge: edge.filter(|p| p.cover.any(|cover| cover > 0.0)).collect(), flat }
    };
    (0..SIZE).map(row).collect()
}

// --- The drop ------------------------------------------------------------------------------------------------

/// A drop of glass on the liquid, as wide as the words in it. It bends what moves under it.
struct Drop {
    half: f32,
    left: usize, // the first column of pixels it touches
    wide: usize, // in squares
    glass: Vec<Dropped>,
    shadow: Vec<(usize, [u8; LANES])>, // where, from its first pixel, and how dark
    behind: Vec<Pixel>,
    frost: Vec<[f32; 3]>, // each square's light
}

struct Dropped {
    to: usize, // the first pixel
    sees: [u32; LANES],               // the pixels behind it that show there
    frosted: [(u32, [f32; 2]); 2],    // at the first and the last, the square and how far into it
    flat: Lanes,
    shine: Lanes,
    mirror: Lanes,
    cover: Lanes,
}

const DROP: f32 = 212.0 * UNIT; // its top
const TALL: f32 = 46.0 * UNIT;
const SQUARE: usize = 12; // pixels, whose mean is what frosted glass shows
const TOP: usize = DROP as usize - SQUARE; // of what is behind it, with a square more on each side
const SQUARES: usize = TALL as usize / SQUARE + 3;

impl Drop {
    fn new(half: f32) -> Drop {
        let glass = Glass { middle: [MIDDLE, DROP + TALL / 2.0], half: [half, TALL / 2.0], bevel: 15.0 * UNIT, bend: 1.3 };
        let reach = 26.0 * UNIT;
        let first = (MIDDLE - half - reach).max(0.0) as usize / LANES;
        let rows = (DROP - reach) as usize..((DROP + TALL + reach + 9.0 * UNIT) as usize).min(SIZE);
        let left = (MIDDLE - half) as usize - SQUARE;
        let wide = (SIZE - 2 * left).div_ceil(SQUARE);
        let (mut pieces, mut shadow) = (Vec::new(), Vec::new());
        for (y, block) in rows.flat_map(|y| (first..BLOCKS - first).map(move |block| (y, block))) {
            let all: [([f32; 2], Lens); LANES] = from_fn(|lane| {
                let p = [(block * LANES + lane) as f32 + 0.5, y as f32 + 0.5];
                (p, glass.lens(p))
            });
            let to = y * SIZE + block * LANES;
            let cover = lanes(&all, |(_, l)| (l.inside + 0.5).clamp(0.0, 1.0));
            let shade = lanes(&all, |(p, _)| {
                let below = |down: f32| -glass.edge([p[0], p[1] - down * UNIT]).0;
                let soft = 1.0 - smooth(-6.0 * UNIT, 26.0 * UNIT, below(9.0));
                soft * soft * 0.55 + (1.0 - smooth(-UNIT, 5.0 * UNIT, below(2.0))) * 0.25
            }) * (1.0 - cover);
            if shade.any(|shade| shade > 0.01) {
                shadow.push((to, shade.0.map(|shade| (shade * 255.0) as u8)));
            }
            if cover.any(|cover| cover > 0.0) {
                pieces.push(Dropped {
                    to,
                    sees: all.map(|(_, l)| (l.sees[1] as u32 - TOP as u32) * SIZE as u32 + l.sees[0] as u32),
                    frosted: [0, LANES - 1].map(|lane| {
                        let square = |x: f32, all: usize| (x / SQUARE as f32 - 0.5).clamp(0.0, all as f32 - 1.001);
                        let [x, y] = all[lane].1.sees;
                        let (x, y) = (square(x - left as f32, wide), square(y - TOP as f32, SQUARES));
                        (y as u32 * wide as u32 + x as u32, [x.fract(), y.fract()])
                    }),
                    flat: lanes(&all, |(_, l)| l.flat),
                    shine: lanes(&all, |(_, l)| l.shine),
                    mirror: lanes(&all, |(_, l)| l.mirror),
                    cover,
                });
            }
        }
        Drop { half, left, wide, glass: pieces, shadow, behind: Vec::new(), frost: Vec::new() }
    }

    fn draw(&mut self, light: &[f32; 256], there: f32, picture: &mut [Pixel]) {
        // What is behind it, before any of it is drawn over.
        self.behind.clear();
        self.behind.extend_from_slice(&picture[TOP * SIZE..][..SQUARES * SQUARE * SIZE]);
        self.frost.clear();
        for (y, x) in (0..SQUARES).flat_map(|y| (0..self.wide).map(move |x| (y, x))) {
            // One pixel in nine says enough.
            let mut sum = [0.0; 3];
            for y in (y * SQUARE + 1..(y + 1) * SQUARE).step_by(3) {
                for pixel in self.behind[y * SIZE + self.left + x * SQUARE..][..SQUARE].iter().step_by(3) {
                    (0..3).for_each(|c| sum[c] += light[pixel[c] as usize]);
                }
            }
            self.frost.push(sum.map(|sum| sum / (SQUARE * SQUARE / 9) as f32));
        }
        let dark = (there * 257.0) as u32; // of 65536, for each step of the shade
        for (to, shade) in &self.shadow {
            for (to, shade) in picture[*to..][..LANES].iter_mut().zip(shade) {
                let stays = 65_536 - u32::from(*shade) * dark;
                *to = to.map(|c| ((u32::from(c) * stays) >> 16) as u8);
            }
        }
        for p in &self.glass {
            let clear = p.sees.map(|at| self.behind[at as usize]);
            let ends = p.frosted.map(|(at, [right, below])| -> [f32; 3] {
                let near = |more: usize| self.frost[at as usize + more];
                let ([a, b], [c, d]) = ([near(0), near(1)], [near(self.wide), near(self.wide + 1)]);
                from_fn(|i| (a[i] + (b[i] - a[i]) * right) * (1.0 - below) + (c[i] + (d[i] - c[i]) * right) * below)
            });
            let frosted = 0.12 + 0.38 * p.flat;
            let around: Color = from_fn(|c| {
                const PART: Lanes = Lanes([0.0, 1.0 / 7.0, 2.0 / 7.0, 3.0 / 7.0, 4.0 / 7.0, 5.0 / 7.0, 6.0 / 7.0, 1.0]);
                mix(Lanes(clear.map(|pixel| light[pixel[c] as usize])), ends[0][c] + (ends[1][c] - ends[0][c]) * PART, frosted)
            });
            let smoke = 0.34 * (0.55 + 0.45 * p.flat);
            let c: Color = from_fn(|c| around[c] + (SMOKE[c] - around[c]) * smoke + 0.005);
            let cap = 1.0 + (capped(&c, 0.045) - 1.0) * p.flat;
            let to = &mut picture[p.to..][..LANES];
            let cover = p.cover * there;
            let value = from_fn(|i| {
                let was = Lanes(from_fn(|lane| f32::from(to[lane][i])));
                mix(was, tone(c[i] * cap + p.shine + p.mirror * (around[i] * 1.6 + 0.012)), cover)
            });
            put(to, value);
        }
    }
}

// --- All of it -----------------------------------------------------------------------------------------------

/// What the water makes of the cells side by side.
#[derive(Clone, Copy)]
struct Water {
    empty: Color,  // the empty glass
    behind: Color, // what shows through the liquid
    threads: Lanes, // of light in it
}

/// A cell's colours, as light and as a screen's values: those of the empty glass, then those of the liquid.
#[derive(Clone, Copy)]
struct Shade {
    light: [Lanes; 6],
    tones: [Lanes; 6],
}

struct Gauge {
    light: [f32; 256], // of a screen's values
    soft: Vec<Soft>,
    rows: Vec<Row>,
    caustics: [Patches; 3],
    threads: [Patches; 2],  // of light behind the glass, and the same seen through frost
    water: [Vec<Water>; 3], // it glides from the first to the second, and the third is being worked out
    shades: Vec<Shade>,
    drop: Drop,
    letters: Letters,
    words: [String; 3],
    time: f64,
    frame: usize,
    liquid: Liquid,
    load: f32,
    heat: f32,
    picture: Vec<Pixel>,
}

impl Gauge {
    fn new() -> Gauge {
        let soft = soft();
        let mut gauge = Gauge {
            light: from_fn(|i| linear(i as f32 / 255.0)),
            rows: rows(),
            caustics: [[0.0; LOW * WIDE]; 3],
            threads: [[0.0; LOW * WIDE]; 2],
            water: from_fn(|_| vec![Water { empty: [Lanes::ZERO; 3], behind: [Lanes::ZERO; 3], threads: Lanes::ZERO }; soft.len()]),
            shades: vec![Shade { light: [Lanes::ZERO; 6], tones: [Lanes::ZERO; 6] }; DOWN * SPAN],
            soft,
            drop: Drop::new(100.0),
            letters: Letters::new(),
            words: Default::default(),
            time: 0.0,
            frame: 2 * GLIDE - 1, // as far as the water has come below
            liquid: Liquid::new(),
            load: 0.0,
            heat: 0.0,
            picture: vec![[0; 4]; SIZE * SIZE],
        };
        (0..2 * GLIDE).for_each(|frame| gauge.drift(frame));
        gauge
    }

    /// Works out the water's next state, a part at a time.
    fn drift(&mut self, frame: usize) {
        match frame % GLIDE {
            0 => self.water.rotate_left(1),
            part @ 1..=3 => {
                let time = (frame / GLIDE * GLIDE) as f64 * f64::from(STEP);
                self.caustics[part - 1] = CAUSTICS[part - 1].draw(time);
            }
            4 => self.gather(),
            _ => self.see(),
        }
    }

    fn gather(&mut self) {
        // To the power of 1.75.
        let sharpen = |x: f32| x * x.sqrt() * x.sqrt().sqrt();
        for (i, to) in self.threads[0].iter_mut().enumerate() {
            *to = sharpen(self.caustics[0][i] * 0.36) + 0.35 * sharpen(self.caustics[1][i] * 0.34);
        }
        self.threads[1] = self.threads[0];
        blur(&mut self.threads[1], 1, WIDE);
        blur(&mut self.threads[1], WIDE, 1);
    }

    fn see(&mut self) {
        let dye = warmth(self.heat);
        let warm = smooth(0.02, 0.45, self.heat) * 0.92;
        let size = 0.34 + 0.30 * self.heat;
        for (p, to) in self.soft.iter().zip(&mut self.water[2]) {
            let warm = (p.far * (1.0 / (size * size))).fade() * warm;
            let light: Color = from_fn(|c| mix(p.cool[c], Lanes([dye[c] * 0.42; LANES]), warm));
            let gray = luma(&light);
            let seen = |place: &Place, frost: Lanes| -> Color {
                let [clear, soft] = self.threads.each_ref().map(|threads| 0.20 + 1.05 * place.see(threads));
                from_fn(|c| mix(light[c] * clear, (gray + (light[c] - gray) * 1.35).at_least(0.0) * soft, frost))
            };
            let empty = seen(&p.sees, 0.12 + 0.43 * p.flat);
            let empty: Color = from_fn(|c| empty[c] * 0.74 + SMOKE[c] * 0.26);
            let cap = 1.0 + (capped(&empty, 0.055) - 1.0) * p.flat;
            *to = Water { empty: empty.map(|c| c * cap), behind: seen(&p.sunk, Lanes([0.45; LANES])), threads: p.sunk.see(&self.caustics[2]) };
        }
    }

    fn step(&mut self, meniscus: &Meniscus) {
        self.time += f64::from(STEP);
        self.frame += 1;
        self.drift(self.frame);

        let gpu = self.time % f64::from(2.0 * TURN) >= f64::from(TURN);
        let Part { load, heat } = if gpu { meniscus.gpu() } else { meniscus.cpu() };
        let follow = |value: &mut f32, to: f32, seconds: f32| *value += (to - *value) * (1.0 - (-3.0 * STEP / seconds).exp());
        // Some liquid stays when there is nothing to do, and a full load leaves its surface in sight. No reading, no liquid.
        follow(&mut self.load, load.as_ref().map_or(0.0, |load| 0.16 + 0.70 * load), 0.35);
        self.liquid.step(self.load);
        let celsius = heat.as_ref().map_or(0.0, |[celsius, _]| *celsius);
        follow(&mut self.heat, ((celsius - 45.0) / 50.0).clamp(0.0, 1.0), 1.2);

        let degrees = heat.as_ref().map_or("–".into(), |[celsius, _]| format!("{celsius:.0}"));
        let detail = match (load, heat) {
            (_, Err(why)) => why,
            (Err(why), _) => format!("Load: {}", why.to_lowercase()),
            (Ok(load), Ok([_, watts])) => format!("{:.0}%    {watts:.0} W", load * 100.0),
        };
        let words = [if gpu { "GPU" } else { "CPU" }.into(), degrees, detail];
        if words != self.words {
            self.words = words;
            self.write();
        }
    }

    fn write(&mut self) {
        let [name, degrees, detail] = &self.words;
        let to = &mut self.letters;
        to.clear();
        to.write(name, 26.0 * UNIT, MIDDLE, 48.0 * UNIT);
        let wide = to.write(degrees, 118.0 * UNIT, MIDDLE, 74.0 * UNIT);
        let mark = 52.0 * UNIT;
        to.write("°", mark, MIDDLE + wide / 2.0 + 2.0 * UNIT + to.wide("°", mark) / 2.0, 88.0 * UNIT);
        let wide = to.write(detail, 24.0 * UNIT, MIDDLE, DROP + 9.0 * UNIT);
        // In steps, so that it keeps its size while the words change a little.
        let half = (wide / 2.0 / 12.0).ceil() * 12.0 + 20.0 * UNIT;
        if half != self.drop.half {
            self.drop = Drop::new(half);
        }
    }

    fn draw(&mut self) {
        let surface = self.liquid.surface();
        let dye = warmth(self.heat);
        self.shade(&dye, &surface);
        self.fill(&dye, &surface);
        self.bubbles(&dye, &surface);
        let turn = (self.time % f64::from(TURN)) as f32;
        let there = rise(turn, 0.1, 0.5) * (1.0 - rise(turn, TURN - GOING, GOING));
        self.drop.draw(&self.light, there, &mut self.picture);
        self.letters.lay(INK, there, &mut self.picture);
    }

    /// Everything soft, cell by cell.
    fn shade(&mut self, dye: &[f32; 3], surface: &Surface) {
        let share = (self.frame % GLIDE) as f32 / GLIDE as f32;
        let fronts: [Lanes; SPAN] = from_fn(|i| Lanes(from_fn(|lane| surface[((i * LANES + lane) * CELL).min(SIZE - 1)][0])));
        for ((p, from), to) in self.soft.iter().zip(&self.water[0]).zip(&self.water[1]) {
            let glide = |from: Lanes, to: Lanes| from + (to - from) * share;
            let empty: Color = from_fn(|c| glide(from.empty[c], to.empty[c]));
            let mut full = empty;
            let depth = (p.y - fronts[p.to % SPAN]) * (1.0 / UNIT);
            if depth.any(|depth| depth > -6.0) {
                let depth = depth.at_least(0.0);
                // It swallows light with depth, and adds some of its own.
                let lit = 0.34 * (depth * (1.0 / 52.0)).fade()
                    + 0.075
                    + glide(from.threads, to.threads) * 0.10 * (depth * (1.0 / 80.0)).fade()
                    + p.carried;
                full = from_fn(|c| {
                    let left = ((0.35 + depth * 0.011) * (1.0 - dye[c])).fade() * 1.15;
                    glide(from.behind[c], to.behind[c]) * left + lit * dye[c]
                });
                let cap = 1.0 + (capped(&full, 0.085) - 1.0) * p.deep;
                full = full.map(|c| c * cap);
            }
            let light = [empty[0], empty[1], empty[2], full[0], full[1], full[2]];
            self.shades[p.to] = Shade { light, tones: light.map(tone) };
        }
    }

    /// The glass and the liquid, pixel by pixel.
    fn fill(&mut self, dye: &[f32; 3], surface: &Surface) {
        let filled = smooth(0.0, 0.02, self.liquid.level);
        let line = dye.map(|dye| dye * 1.3 + 0.26);
        let back_line = dye.map(|dye| dye * 0.45 + 0.05);
        // For each block, the front, the back and the glint between them, and from which row to which they show.
        let tops: [([Lanes; 3], [f32; 2]); BLOCKS] = from_fn(|block| {
            let all: [[f32; 3]; LANES] = from_fn(|lane| {
                let [front, back, slope] = surface[block * LANES + lane];
                // The light glints off the slopes that face it.
                let facing = (-slope * 1.4 * LIGHT[0] - LIGHT[1]) / ((slope * 1.4).hypot(1.0) * LIGHT[0].hypot(LIGHT[1]).hypot(0.4));
                [front, back, 0.10 * facing.max(0.0).powi(24)]
            });
            let (first, last) = all.iter().fold((f32::MAX, f32::MIN), |(first, last), p| (first.min(p[0]).min(p[1]), last.max(p[0])));
            (from_fn(|k| lanes(&all, |values| values[k])), if filled > 0.0 { [first - 6.0, last + 6.0] } else { [f32::MAX; 2] })
        });
        let mut row = [Shade { light: [Lanes::ZERO; 6], tones: [Lanes::ZERO; 6] }; SPAN];
        for (y, pixels) in self.rows.iter().enumerate() {
            let above = &self.shades[y / CELL * SPAN..][..2 * SPAN];
            let share = ((y % CELL) as f32 + 0.5) / CELL as f32;
            let y = y as f32 + 0.5;
            for i in 0..SPAN {
                let between = |of: fn(&Shade) -> &[Lanes; 6]| -> [Lanes; 6] {
                    let (a, b) = (of(&above[i]), of(&above[i + SPAN]));
                    from_fn(|k| a[k] + (b[k] - a[k]) * share)
                };
                row[i] = Shade { light: between(|s| &s.light), tones: between(|s| &s.tones) };
            }
            // Two cells and a bit lie under a block's pixels.
            let spread = |block: usize, of: fn(&Shade) -> &[Lanes; 6], first: usize| -> Color {
                const PART: Lanes = Lanes([0.125, 0.375, 0.625, 0.875, 0.125, 0.375, 0.625, 0.875]);
                let cell = block * (LANES / CELL);
                let (here, next) = (of(&row[cell / LANES]), of(&row[(cell + 2) / LANES]));
                from_fn(|c| {
                    let k = first + c;
                    let (a, b, c) = (here[k].0[cell % LANES], here[k].0[cell % LANES + 1], next[k].0[(cell + 2) % LANES]);
                    let (left, right) = (b - a, c - b);
                    Lanes([a, a, a, a, b, b, b, b]) + Lanes([left, left, left, left, right, right, right, right]) * PART
                })
            };
            // Where the liquid's top shows.
            let top = |block: usize, empty: Color| -> Color {
                let ([front, back, glint], _) = tops[block];
                let (below, behind) = (y - front, y - back);
                let body = (below * (1.0 / 1.4) + 0.5).between(0.0, 1.0) * filled;
                // It is seen from a little above.
                let sheet = (behind * (1.0 / 1.4) + 0.5).between(0.0, 1.0) * filled * (1.0 - body);
                let across = (behind / (front - back).at_least(1.0)).between(0.0, 1.0);
                let top: Color = from_fn(|c| dye[c] * (0.16 + 0.39 * across) + empty[c] * 0.6);
                let cap = 0.2 + 0.8 * capped(&top, 0.16);
                let near = (below * below * (1.0 / (1.65 * 1.65))).fade() * filled;
                let far = (behind * behind * (1.0 / 1.44)).fade() * filled * (1.0 - body);
                let full = spread(block, |s| &s.light, 3);
                from_fn(|c| mix(mix(empty[c], top[c] * cap + glint, sheet), full[c], body) + near * line[c] + far * back_line[c])
            };
            let to = &mut self.picture[y as usize * SIZE..][..SIZE];
            for block in pixels.flat.clone() {
                let [first, last] = tops[block].1;
                let value = if y <= first {
                    spread(block, |s| &s.tones, 0)
                } else if y >= last {
                    spread(block, |s| &s.tones, 3)
                } else {
                    top(block, spread(block, |s| &s.light, 0)).map(tone)
                };
                put(&mut to[block * LANES..], value);
            }
            for p in &pixels.edge {
                let ([front, ..], [first, last]) = tops[p.block];
                let empty = spread(p.block, |s| &s.light, 0);
                let full = if y <= first {
                    empty
                } else if y >= last {
                    spread(p.block, |s| &s.light, 3)
                } else {
                    top(p.block, empty)
                };
                let wet = ((y - front) * (1.0 / (16.0 * UNIT)) + 0.5).between(0.0, 1.0) * p.wall * filled;
                let value = |c: usize| {
                    let light = mix(empty[c], full[c], p.within) + wet * dye[c];
                    tone(light + p.shine[c] + p.mirror * (empty[c] * 2.0 + 0.012)) * p.cover
                };
                put(&mut to[p.block * LANES..], from_fn(value));
            }
        }
    }

    /// They rise through the liquid, more of them the fuller it is.
    fn bubbles(&mut self, dye: &[f32; 3], surface: &Surface) {
        for i in 0..9 {
            let a = ((i as f32 * 78.233).sin() * 43_758.547).rem_euclid(1.0);
            let b = (a * 91.17).fract();
            let risen = (self.time * f64::from(0.10 + 0.12 * b) + f64::from(b * 7.0)).fract() as f32;
            let x = LEFT + WITHIN * (0.08 + 0.84 * (a * 37.7).fract()) + (risen * 19.0 + a * 40.0).sin() * 3.0 * UNIT;
            let y = LEFT + WITHIN + (surface[x as usize][0] - LEFT - WITHIN) * risen;
            let round = (1.2 + 1.8 * b) * UNIT * (0.7 + 0.5 * risen);
            let there = smooth(a, a + 0.1, self.liquid.level) * smooth(0.0, 0.08, risen) * smooth(1.0, 0.93, risen);
            if there <= 0.0 || (x - MIDDLE).hypot(y - MIDDLE) > WITHIN / 2.0 - 8.0 {
                continue;
            }
            for (py, px) in (y as usize - 6..y as usize + 7).flat_map(|py| (x as usize - 6..x as usize + 7).map(move |px| (py, px))) {
                let from = [px as f32 + 0.5 - x, py as f32 + 0.5 - y];
                let far = from[0].hypot(from[1]) / round;
                let ring = smooth(1.15, 0.95, far) * smooth(0.35, 0.95, far);
                let glint = smooth(0.45, 0.0, (from[0] / round + 0.35).hypot(from[1] / round + 0.35));
                let much = (ring * 0.55 + glint) * there;
                if much > 0.0 {
                    let to = &mut self.picture[py * SIZE + px];
                    let light = from_fn(|c| if c < 3 { self.light[to[c] as usize] + much * (dye[c] * 0.6 + 0.10) } else { 0.0 });
                    (0..3).for_each(|c| to[c] = tone(Lanes(light)).0[c] as u8);
                }
            }
        }
    }
}

/// Draws the gauge until nobody looks, as fast as the player takes the pictures. It ends too when Meniscus's collector has
/// stopped, and the player, which starts it again, looks for the next one and says so if there is none.
pub fn run(meniscus: Meniscus, frames: SyncSender<Vec<u8>>) {
    let (mut gauge, jpeg) = (Gauge::new(), Jpeg::new());
    while !meniscus.silent() {
        gauge.step(&meniscus);
        gauge.draw();
        if frames.send(jpeg.code(&gauge.picture)).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// Films the gauge with what Meniscus reads now, two turns long, to look at: gauge.mjpeg in FILM's folder.
    #[test]
    fn film() {
        let meniscus = Meniscus::open().unwrap();
        let (mut gauge, jpeg) = (Gauge::new(), Jpeg::new());
        let mut film = Vec::new();
        let mut took = [Duration::ZERO; 3];
        const FRAMES: u32 = 480;
        for _ in 0..FRAMES {
            let start = Instant::now();
            gauge.step(&meniscus);
            let stepped = Instant::now();
            gauge.draw();
            let drawn = Instant::now();
            film.extend(jpeg.code(&gauge.picture));
            took[0] += stepped - start;
            took[1] += drawn - stepped;
            took[2] += drawn.elapsed();
        }
        println!("a frame takes {:?} to step, draw and code, {} KB", took.map(|took| took / FRAMES), film.len() / FRAMES as usize / 1024);
        std::fs::write(std::path::Path::new(&std::env::var("FILM").unwrap()).join("gauge.mjpeg"), film).unwrap();
    }
}
