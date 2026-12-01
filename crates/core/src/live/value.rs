//! Values a live cell can hold, and the lock-free storage they live in.

use std::sync::atomic::{AtomicU64, Ordering, fence};

/// The most words a [`LiveValue`] may take (64 bytes).
pub const MAX_WORDS: usize = 8;

/// A plain value a [`LiveCell`](super::LiveCell) can hold: `Copy`, comparable,
/// and encodable as up to [`MAX_WORDS`] 64-bit words, so writing it is a few
/// atomic stores with no lock and no allocation.
///
/// Implemented for the scalars, `bool`, `Option`s of the scalars, and arrays of
/// `f32` and `f64`. Implement it for a small struct by packing its fields:
///
/// ```
/// use guiraffe_core::live::LiveValue;
///
/// #[derive(Clone, Copy, PartialEq, Default)]
/// struct Level { peak: f32, rms: f32 }
///
/// impl LiveValue for Level {
///     const WORDS: usize = 1;
///     fn encode(self, out: &mut [u64]) {
///         out[0] = u64::from(self.peak.to_bits()) | u64::from(self.rms.to_bits()) << 32;
///     }
///     fn decode(words: &[u64]) -> Self {
///         Level { peak: f32::from_bits(words[0] as u32), rms: f32::from_bits((words[0] >> 32) as u32) }
///     }
/// }
/// ```
pub trait LiveValue: Copy + PartialEq + Send + 'static {
    /// Words used, 1 to [`MAX_WORDS`].
    const WORDS: usize;
    /// Writes the value into `out` (`WORDS` long).
    fn encode(self, out: &mut [u64]);
    /// Reads a value written by [`LiveValue::encode`] (`words` is `WORDS` long).
    fn decode(words: &[u64]) -> Self;
}

macro_rules! scalar {
    ($($t:ty => $to:expr, $from:expr;)*) => {$(
        impl LiveValue for $t {
            const WORDS: usize = 1;
            fn encode(self, out: &mut [u64]) {
                if let Some(w) = out.first_mut() {
                    *w = ($to)(self);
                }
            }
            fn decode(words: &[u64]) -> Self {
                ($from)(words.first().copied().unwrap_or(0))
            }
        }
    )*};
}

scalar! {
    f32 => |v: f32| u64::from(v.to_bits()), |w: u64| f32::from_bits(w as u32);
    f64 => f64::to_bits, f64::from_bits;
    u8 => u64::from, |w: u64| w as u8;
    u16 => u64::from, |w: u64| w as u16;
    u32 => u64::from, |w: u64| w as u32;
    u64 => |v| v, |w| w;
    usize => |v: usize| v as u64, |w: u64| w as usize;
    i32 => |v: i32| v as u32 as u64, |w: u64| w as u32 as i32;
    i64 => |v: i64| v as u64, |w: u64| w as i64;
    bool => u64::from, |w: u64| w != 0;
}

/// `Option<T>` of a one-word value takes two words (a tag and the value).
impl<T: LiveValue> LiveValue for Option<T> {
    const WORDS: usize = T::WORDS + 1;
    fn encode(self, out: &mut [u64]) {
        let (tag, rest) = match out.split_first_mut() {
            Some(parts) => parts,
            None => return,
        };
        match self {
            Some(v) => {
                *tag = 1;
                v.encode(rest);
            }
            None => {
                *tag = 0;
                rest.iter_mut().for_each(|w| *w = 0);
            }
        }
    }
    fn decode(words: &[u64]) -> Self {
        match words.split_first() {
            Some((1, rest)) => Some(T::decode(rest)),
            _ => None,
        }
    }
}

impl<const N: usize> LiveValue for [f32; N] {
    const WORDS: usize = N.div_ceil(2);
    fn encode(self, out: &mut [u64]) {
        for (w, pair) in out.iter_mut().zip(self.chunks(2)) {
            let lo = u64::from(pair.first().copied().unwrap_or(0.).to_bits());
            let hi = u64::from(pair.get(1).copied().unwrap_or(0.).to_bits());
            *w = lo | hi << 32;
        }
    }
    fn decode(words: &[u64]) -> Self {
        let mut v = [0.; N];
        for (i, x) in v.iter_mut().enumerate() {
            let w = words.get(i / 2).copied().unwrap_or(0);
            *x = f32::from_bits((w >> (32 * (i % 2))) as u32);
        }
        v
    }
}

impl<const N: usize> LiveValue for [f64; N] {
    const WORDS: usize = N;
    fn encode(self, out: &mut [u64]) {
        for (w, x) in out.iter_mut().zip(self) {
            *w = x.to_bits();
        }
    }
    fn decode(words: &[u64]) -> Self {
        let mut v = [0.; N];
        for (x, w) in v.iter_mut().zip(words) {
            *x = f64::from_bits(*w);
        }
        v
    }
}

/// The words of one value. One word is a single atomic; more use a seqlock
/// whose writers never wait on readers.
pub(crate) struct Slot {
    seq: AtomicU64,
    words: [AtomicU64; MAX_WORDS],
}

impl Slot {
    pub(crate) fn new<T: LiveValue>(value: T) -> Self {
        let slot = Self {
            seq: AtomicU64::new(0),
            words: Default::default(),
        };
        slot.write(value);
        slot
    }

    /// Stores `value`. Wait-free for one word; with more, writers serialise on
    /// the sequence (a bounded spin only when two threads write one cell).
    pub(crate) fn write<T: LiveValue>(&self, value: T) {
        let mut buf = [0u64; MAX_WORDS];
        let n = T::WORDS.min(MAX_WORDS);
        value.encode(&mut buf[..n]);
        if n == 1 {
            self.words[0].store(buf[0], Ordering::Release);
            return;
        }
        // Take the sequence from even to odd.
        let mut seq = self.seq.load(Ordering::Relaxed);
        loop {
            if seq % 2 == 1 {
                std::hint::spin_loop();
                seq = self.seq.load(Ordering::Relaxed);
                continue;
            }
            match self
                .seq
                .compare_exchange_weak(seq, seq + 1, Ordering::Acquire, Ordering::Relaxed)
            {
                Ok(_) => break,
                Err(now) => seq = now,
            }
        }
        fence(Ordering::Release);
        for (w, b) in self.words.iter().zip(&buf[..n]) {
            w.store(*b, Ordering::Relaxed);
        }
        self.seq.store(seq + 2, Ordering::Release);
    }

    /// The latest value. Retries a torn read; never blocks a writer.
    pub(crate) fn read<T: LiveValue>(&self) -> T {
        let n = T::WORDS.min(MAX_WORDS);
        let mut buf = [0u64; MAX_WORDS];
        if n == 1 {
            buf[0] = self.words[0].load(Ordering::Acquire);
            return T::decode(&buf[..1]);
        }
        loop {
            let before = self.seq.load(Ordering::Acquire);
            if before % 2 == 1 {
                std::hint::spin_loop();
                continue;
            }
            for (b, w) in buf.iter_mut().zip(&self.words[..n]) {
                *b = w.load(Ordering::Relaxed);
            }
            fence(Ordering::Acquire);
            if self.seq.load(Ordering::Relaxed) == before {
                return T::decode(&buf[..n]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round<T: LiveValue + std::fmt::Debug>(v: T) {
        let slot = Slot::new(v);
        assert_eq!(slot.read::<T>(), v);
    }

    #[test]
    fn values_round_trip() {
        round(1.5f32);
        round(-2.25f64);
        round(u64::MAX);
        round(-7i32);
        round(-7i64);
        round(true);
        round(Some(3.5f64));
        round(None::<f64>);
        round(Some(12usize));
        round([1.0f32, 2.0, 3.0]);
        round([1.0f64, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]);
        round([0.5f32; 16]);
    }

    #[test]
    fn a_seqlock_read_is_never_torn() {
        let slot = std::sync::Arc::new(Slot::new([0.0f64; 8]));
        let writer = {
            let slot = slot.clone();
            std::thread::spawn(move || {
                for i in 0..20_000 {
                    slot.write([i as f64; 8]);
                }
            })
        };
        for _ in 0..20_000 {
            let v = slot.read::<[f64; 8]>();
            assert!(v.iter().all(|x| *x == v[0]), "torn: {v:?}");
        }
        assert!(writer.join().is_ok());
    }
}
