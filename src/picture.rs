//! The picture that goes to the screen, and its JPEG. The coder knows only this one kind of picture, and does it in a
//! fraction of the time that a library takes: it works out eight numbers at once, and codes only what is not 0.

use crate::lanes::{LANES, Lanes};
use std::{
    arch::x86_64::{
        __m256, __m256i, _CMP_GT_OQ, _mm256_add_epi32, _mm256_and_si256, _mm256_cmp_ps, _mm256_cvtepi32_ps, _mm256_hadd_epi32,
        _mm256_loadu_si256, _mm256_madd_epi16, _mm256_movemask_ps, _mm256_permute2f128_ps, _mm256_permute4x64_epi64, _mm256_set1_epi32,
        _mm256_set1_ps, _mm256_setzero_si256, _mm256_srli_epi32, _mm256_unpackhi_ps, _mm256_unpacklo_ps,
    },
    array::from_fn,
    mem::transmute,
};

pub const SIZE: usize = 480;

/// Red, green, blue and a byte that is left alone.
pub type Pixel = [u8; 4];

/// Pixels side by side, from a screen's values, 0 to 255.
#[inline(always)]
pub fn put(to: &mut [Pixel], color: [Lanes; 3]) {
    let whole = color.map(|c| c.0.map(|c| unsafe { (c + 0.5).to_int_unchecked::<i32>() }));
    for (i, to) in to[..LANES].iter_mut().enumerate() {
        *to = (whole[0][i] | whole[1][i] << 8 | whole[2][i] << 16).to_le_bytes();
    }
}

/// How coarsely it rounds, by frequency: brightness, then colour. The standard's tables, at QUALITY.
const QUALITY: u32 = 80;
const ROUGH: [[u32; 64]; 2] = [
    [
        16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56, 14, 17, 22, 29, 51, 87, 80, 62, 18,
        22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113, 92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
    ],
    [
        17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99, 47, 66, 99, 99, 99, 99, 99, 99, 99, 99,
        99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    ],
];
/// Where in a block the numbers of the file's order are.
const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50,
    43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// The standard's codes: how many there are of each length from 1 to 16 bits, and what they stand for.
type Codes = ([u8; 16], &'static [u8]);
const FIRSTS: [Codes; 2] = [
    ([0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0], &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
    ([0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0], &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
];
#[rustfmt::skip]
const RESTS: [Codes; 2] = [
    ([0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7D], &[
        0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xA1, 0x08,
        0x23, 0x42, 0xB1, 0xC1, 0x15, 0x52, 0xD1, 0xF0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0A, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x25, 0x26, 0x27, 0x28,
        0x29, 0x2A, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59,
        0x5A, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
        0x8A, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9A, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xA9, 0xAA, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6,
        0xB7, 0xB8, 0xB9, 0xBA, 0xC2, 0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6, 0xD7, 0xD8, 0xD9, 0xDA, 0xE1, 0xE2,
        0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xEA, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0xFA,
    ]),
    ([0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77], &[
        0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71, 0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91,
        0xA1, 0xB1, 0xC1, 0x09, 0x23, 0x33, 0x52, 0xF0, 0x15, 0x62, 0x72, 0xD1, 0x0A, 0x16, 0x24, 0x34, 0xE1, 0x25, 0xF1, 0x17, 0x18, 0x19, 0x1A, 0x26,
        0x27, 0x28, 0x29, 0x2A, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58,
        0x59, 0x5A, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87,
        0x88, 0x89, 0x8A, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9A, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xA9, 0xAA, 0xB2, 0xB3, 0xB4,
        0xB5, 0xB6, 0xB7, 0xB8, 0xB9, 0xBA, 0xC2, 0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6, 0xD7, 0xD8, 0xD9, 0xDA,
        0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xEA, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0xFA,
    ]),
];

type Block = [Lanes; 8];

/// Brightness or colour: what its frequencies are multiplied by before they are rounded, and the bits and length of
/// each code, for a block's first number and for the rest.
struct Kind {
    finer: Block,
    first: [(u32, u32); 256],
    rest: [(u32, u32); 256],
}

pub struct Jpeg {
    head: Vec<u8>, // all that comes before the picture's own bits, the same each time
    kinds: [Kind; 2],
}

impl Jpeg {
    pub fn new() -> Jpeg {
        let rough = ROUGH.map(|table| table.map(|q| ((q * (200 - 2 * QUALITY) + 50) / 100).clamp(1, 255)));
        let [high, low] = (SIZE as u16).to_be_bytes();
        let mut head = vec![0xFF, 0xD8];
        let mut part = |kind: u8, what: &[u8]| {
            head.extend([0xFF, kind]);
            head.extend((what.len() as u16 + 2).to_be_bytes());
            head.extend(what);
        };
        part(0xE0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
        for (i, table) in rough.iter().enumerate() {
            part(0xDB, &[&[i as u8][..], &ZIGZAG.map(|at| table[at] as u8)].concat());
        }
        // Three parts, of which the first has two pixels each way for one of the others.
        part(0xC0, &[8, high, low, high, low, 3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
        for (class, codes) in [FIRSTS, RESTS].iter().enumerate() {
            for (i, (lengths, stand_for)) in codes.iter().enumerate() {
                part(0xC4, &[&[(class << 4 | i) as u8][..], lengths, stand_for].concat());
            }
        }
        part(0xDA, &[3, 1, 0x00, 2, 0x11, 3, 0x11, 0, 63, 0]);

        let kind = |i: usize| {
            // The transform below leaves each frequency too large by these, across and down.
            let more = [1.0, 1.387_039_8, 1.306_563, 1.175_875_6, 1.0, 0.785_694_96, 0.541_196_1, 0.275_899_38];
            let finer = |across: usize| Lanes(from_fn(|down| 1.0 / (8.0 * more[across] * more[down] * rough[i][down * 8 + across] as f32)));
            Kind { finer: from_fn(finer), first: codes(&FIRSTS[i]), rest: codes(&RESTS[i]) }
        };
        Jpeg { head, kinds: from_fn(kind) }
    }

    pub fn code(&self, picture: &[Pixel]) -> Vec<u8> {
        let mut file = Vec::with_capacity(64 * 1024);
        file.extend_from_slice(&self.head);
        let mut bits = Bits { file, waiting: 0, count: 0 };
        let mut before = [0; 3];
        const SIDE: usize = 2 * LANES; // sixteen pixels each way are coded together
        for corner in (0..SIZE).step_by(SIDE).flat_map(|y| (0..SIZE).step_by(SIDE).map(move |x| y * SIZE + x)) {
            let mut bright = [[Lanes::ZERO; 8]; 4];
            let mut colors = [[Lanes::ZERO; 8]; 2];
            for y in (0..SIDE).step_by(2) {
                // For the colours, four pixels are added up to one.
                let mut four = [[none(); 2]; 2];
                for y in [y, y + 1] {
                    for half in 0..2 {
                        let [red_blue, green] = split(&picture[corner + y * SIZE + half * LANES..][..LANES]);
                        bright[y / LANES * 2 + half][y % LANES] = weigh([red_blue, green], [0.299, 0.587, 0.114], 1.0) - 128.0;
                        four[0][half] = plus(four[0][half], red_blue);
                        four[1][half] = plus(four[1][half], green);
                    }
                }
                let four = four.map(|[left, right]| beside(left, right));
                colors[0][y / 2] = weigh(four, [-0.168_736, -0.331_264, 0.5], 0.25);
                colors[1][y / 2] = weigh(four, [0.5, -0.418_688, -0.081_312], 0.25);
            }
            for block in &bright {
                bits.block(block, &self.kinds[0], &mut before[0]);
            }
            for (block, before) in colors.iter().zip(&mut before[1..]) {
                bits.block(block, &self.kinds[1], before);
            }
        }
        bits.end()
    }
}

// Eight pixels as whole numbers of 16 bits: red and blue in turns, and green with nothing beside it.

fn none() -> __m256i {
    unsafe { _mm256_setzero_si256() }
}

#[inline(always)]
fn split(pixels: &[Pixel]) -> [__m256i; 2] {
    assert!(pixels.len() == LANES);
    unsafe {
        let (all, low) = (_mm256_loadu_si256(pixels.as_ptr().cast()), _mm256_set1_epi32(0x00FF_00FF));
        [_mm256_and_si256(all, low), _mm256_and_si256(_mm256_srli_epi32::<8>(all), _mm256_set1_epi32(0xFF))]
    }
}

#[inline(always)]
fn plus(a: __m256i, b: __m256i) -> __m256i {
    unsafe { _mm256_add_epi32(a, b) }
}

/// Adds up each two neighbours of sixteen pixels.
#[inline(always)]
fn beside(left: __m256i, right: __m256i) -> __m256i {
    unsafe { _mm256_permute4x64_epi64::<0b11_01_10_00>(_mm256_hadd_epi32(left, right)) }
}

/// So much red, green and blue.
#[inline(always)]
fn weigh([red_blue, green]: [__m256i; 2], much: [f32; 3], times: f32) -> Lanes {
    const ONE: f32 = 32_768.0;
    unsafe {
        let [red, green_, blue] = much.map(|much| (much * ONE) as i32);
        let sum = _mm256_add_epi32(
            _mm256_madd_epi16(red_blue, _mm256_set1_epi32(blue << 16 | red & 0xFFFF)),
            _mm256_madd_epi16(green, _mm256_set1_epi32(green_ & 0xFFFF)),
        );
        transmute::<__m256, Lanes>(_mm256_cvtepi32_ps(sum)) * (times / ONE)
    }
}

/// The bits and the length of the code for each thing that has one.
fn codes((lengths, stand_for): &Codes) -> [(u32, u32); 256] {
    let mut codes = [(0, 0); 256];
    let mut code = 0;
    let mut each = stand_for.iter();
    for (length, &count) in lengths.iter().enumerate() {
        for &what in each.by_ref().take(count.into()) {
            codes[usize::from(what)] = (code, length as u32 + 1);
            code += 1;
        }
        code <<= 1;
    }
    codes
}

/// A cosine transform down all eight columns (Arai, Agui and Nakajima's).
#[inline(always)]
fn waves(d: Block) -> Block {
    const HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;
    let [a0, a1, a2, a3] = [d[0] + d[7], d[1] + d[6], d[2] + d[5], d[3] + d[4]];
    let [a7, a6, a5, a4] = [d[0] - d[7], d[1] - d[6], d[2] - d[5], d[3] - d[4]];
    let (b0, b1, b2, b3) = (a0 + a3, a1 + a2, a1 - a2, a0 - a3);
    let turn = (b2 + b3) * HALF;
    let (c0, c1, c2) = (a4 + a5, a5 + a6, a6 + a7);
    let z5 = (c0 - c2) * 0.382_683_43;
    let (z2, z4, z3) = (c0 * 0.541_196_1 + z5, c2 * 1.306_563 + z5, c1 * HALF);
    let (z11, z13) = (a7 + z3, a7 - z3);
    [b0 + b1, z11 + z4, b3 + turn, z13 - z2, b0 - b1, z13 + z2, b3 - turn, z11 - z4]
}

/// Rows to columns.
#[inline(always)]
fn turned(block: Block) -> Block {
    unsafe {
        let r: [__m256; 8] = transmute(block);
        let t: [__m256; 8] = from_fn(|i| {
            let (a, b) = (r[i / 4 * 4 + i % 2], r[i / 4 * 4 + i % 2 + 2]);
            if i % 4 < 2 { _mm256_unpacklo_ps(a, b) } else { _mm256_unpackhi_ps(a, b) }
        });
        let quarter = |i: usize| -> [__m256; 4] {
            [
                _mm256_unpacklo_ps(t[i], t[i + 1]),
                _mm256_unpackhi_ps(t[i], t[i + 1]),
                _mm256_unpacklo_ps(t[i + 2], t[i + 3]),
                _mm256_unpackhi_ps(t[i + 2], t[i + 3]),
            ]
        };
        let (top, low) = (quarter(0), quarter(4));
        transmute::<[__m256; 8], Block>(from_fn(|i| {
            if i < 4 { _mm256_permute2f128_ps::<0x20>(top[i], low[i]) } else { _mm256_permute2f128_ps::<0x31>(top[i - 4], low[i - 4]) }
        }))
    }
}

/// Where in the file's order each number is, by how far across and then how far down.
const PLACES: [u8; 64] = {
    let mut places = [0; 64];
    let mut i = 0;
    while i < 64 {
        places[ZIGZAG[i] % 8 * 8 + ZIGZAG[i] / 8] = i as u8;
        i += 1;
    }
    places
};

struct Bits {
    file: Vec<u8>,
    waiting: u64, // the lowest `count` bits
    count: u32,
}

impl Bits {
    #[inline(always)]
    fn add(&mut self, bits: u32, count: u32) {
        self.waiting = self.waiting << count | u64::from(bits);
        self.count += count;
        if self.count >= 32 {
            self.count -= 32;
            let four = (self.waiting >> self.count) as u32;
            let marks = (!four).wrapping_sub(0x0101_0101) & four & 0x8080_8080; // not 0 if a byte is FF
            if marks == 0 {
                self.file.extend_from_slice(&four.to_be_bytes());
            } else {
                four.to_be_bytes().into_iter().for_each(|byte| self.byte(byte));
            }
        }
    }

    /// An FF that is not a mark has a 0 after it.
    fn byte(&mut self, byte: u8) {
        self.file.push(byte);
        if byte == 0xFF {
            self.file.push(0);
        }
    }

    /// A number: the code for how many bits it has, after `zeros` numbers that are 0, and then those bits.
    #[inline(always)]
    fn number(&mut self, value: i32, zeros: u32, codes: &[(u32, u32); 256]) {
        let long = 32 - value.unsigned_abs().leading_zeros();
        let (code, length) = codes[(zeros << 4 | long) as usize];
        let own = (value + (value >> 31)) as u32 & ((1 << long) - 1);
        self.add(code << long | own, length + long);
    }

    #[inline(always)]
    fn block(&mut self, block: &Block, kind: &Kind, before: &mut i32) {
        let much = waves(turned(waves(*block)));
        let mut numbers = [0.0; 64];
        let mut some = 0u64; // a bit for each number that is not 0
        for (i, (much, finer)) in much.into_iter().zip(kind.finer).enumerate() {
            let much = much * finer;
            numbers[i * LANES..][..LANES].copy_from_slice(&much.0);
            let large = unsafe {
                let size = transmute::<Lanes, __m256>(much.map(f32::abs));
                _mm256_movemask_ps(_mm256_cmp_ps::<_CMP_GT_OQ>(size, _mm256_set1_ps(0.5)))
            };
            some |= (large as u64) << (i * LANES);
        }
        let mut left = 0u64; // the same in the file's order
        while some != 0 {
            left |= 1 << PLACES[some.trailing_zeros() as usize];
            some &= some - 1;
        }
        let value = |place: u32| {
            let at = ZIGZAG[place as usize];
            numbers[at % 8 * 8 + at / 8].round_ties_even() as i32
        };
        let first = value(0);
        self.number(first - *before, 0, &kind.first);
        *before = first;
        left &= !1;
        let mut done = 0;
        while left != 0 {
            let place = left.trailing_zeros();
            let mut zeros = place - done - 1;
            while zeros > 15 {
                self.add(kind.rest[0xF0].0, kind.rest[0xF0].1);
                zeros -= 16;
            }
            self.number(value(place), zeros, &kind.rest);
            done = place;
            left &= left - 1;
        }
        if done < 63 {
            self.add(kind.rest[0].0, kind.rest[0].1);
        }
    }

    fn end(mut self) -> Vec<u8> {
        self.add(0x7F, 7); // fills up the last byte
        while self.count >= 8 {
            self.count -= 8;
            self.byte((self.waiting >> self.count) as u8);
        }
        self.file.extend([0xFF, 0xD9]);
        self.file
    }
}
