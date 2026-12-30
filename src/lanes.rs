//! Eight numbers at once. Written so that the compiler makes one instruction of each step.

use std::{
    array::from_fn,
    ops::{Add, AddAssign, Mul, Sub},
};

pub const LANES: usize = 8;

#[derive(Clone, Copy)]
#[repr(align(32))]
pub struct Lanes(pub [f32; LANES]);

macro_rules! steps {
    ($($Step:ident $step:ident $sign:tt),*) => {$(
        impl $Step for Lanes {
            type Output = Lanes;
            #[inline(always)]
            fn $step(self, other: Lanes) -> Lanes {
                Lanes(from_fn(|i| self.0[i] $sign other.0[i]))
            }
        }
        impl $Step<f32> for Lanes {
            type Output = Lanes;
            #[inline(always)]
            fn $step(self, other: f32) -> Lanes {
                self $sign Lanes([other; LANES])
            }
        }
        impl $Step<Lanes> for f32 {
            type Output = Lanes;
            #[inline(always)]
            fn $step(self, other: Lanes) -> Lanes {
                Lanes([self; LANES]) $sign other
            }
        }
    )*};
}
steps!(Add add +, Sub sub -, Mul mul *);

impl AddAssign for Lanes {
    #[inline(always)]
    fn add_assign(&mut self, other: Lanes) {
        *self = *self + other;
    }
}

impl Lanes {
    pub const ZERO: Lanes = Lanes([0.0; LANES]);

    #[inline(always)]
    pub fn map(self, f: impl Fn(f32) -> f32) -> Lanes {
        Lanes(from_fn(|i| f(self.0[i])))
    }

    #[inline(always)]
    pub fn sqrt(self) -> Lanes {
        self.map(f32::sqrt)
    }

    #[inline(always)]
    pub fn at_least(self, low: f32) -> Lanes {
        self.map(|x| if x > low { x } else { low })
    }

    #[inline(always)]
    pub fn at_most(self, high: f32) -> Lanes {
        self.map(|x| if x < high { x } else { high })
    }

    #[inline(always)]
    pub fn between(self, low: f32, high: f32) -> Lanes {
        self.at_least(low).at_most(high)
    }

    #[inline(always)]
    pub fn lower(self, other: Lanes) -> Lanes {
        Lanes(from_fn(|i| if self.0[i] < other.0[i] { self.0[i] } else { other.0[i] }))
    }

    #[inline(always)]
    pub fn any(self, is: impl Fn(f32) -> bool) -> bool {
        self.0.iter().fold(false, |any, &x| any | is(x))
    }

    /// Whole powers.
    #[inline(always)]
    pub fn power(self, mut n: u32) -> Lanes {
        let (mut square, mut all) = (self, Lanes([1.0; LANES]));
        while n > 0 {
            if n & 1 == 1 {
                all = all * square;
            }
            square = square * square;
            n >>= 1;
        }
        all
    }
}
