//! Partitioned overlap-save frequency-domain convolution for mono 1024-sample
//! `chad.dll` reverb streams.

use super::complex::ComplexConvolution;
use super::fft::{
    CFFT_HALF, FFT_SIZE, HALF_BINS, IFFT_SCALE, Spectrum, bit_reverse_swap, c2r_pack, fft_plan,
    fft1024, pack_zero_padded_input, r2c_unpack,
};
use super::{BLOCK_SIZE, CONVOLUTION, StreamDesc};

const IR_SENTINEL: u32 = 0xFFFF_ACE1;

/// Circular ring index `delay` partitions behind `head` (`0 <= delay < len`).
#[inline(always)]
fn ring_slot(head: usize, len: usize, delay: usize) -> usize {
    debug_assert!(head < len && delay < len);
    if head >= delay {
        head - delay
    } else {
        head + len - delay
    }
}

#[inline(always)]
fn ring_next(head: usize, len: usize) -> usize {
    debug_assert!(head < len);
    if head + 1 == len { 0 } else { head + 1 }
}

/// The title's partitioned frequency-domain IR for a mono 1024-sample
/// convolution stream: whole partitions of `FFT_SIZE` floats, without the
/// sentinel partition that may end them.
fn title_ir(desc: &StreamDesc) -> Option<&[f32]> {
    let (kind, frames, channels, ir_floats, ir) = (
        desc.kind,
        desc.frames,
        desc.channels,
        desc.ir_floats,
        desc.ir,
    );
    if kind != CONVOLUTION || channels != 1 || frames != BLOCK_SIZE as u32 || ir.is_null() {
        return None;
    }
    let mut num_partitions = (ir_floats as usize) / FFT_SIZE;
    if num_partitions == 0 {
        return None;
    }
    // The title's IR is f32-aligned, the same contract as Command.input/output.
    debug_assert!(ir.is_aligned());
    // SAFETY: num_partitions * FFT_SIZE floats of the title's, per StreamDesc.
    let ir_slice = unsafe { std::slice::from_raw_parts(ir, num_partitions * FFT_SIZE) };
    if ir_slice[(num_partitions - 1) * FFT_SIZE].to_bits() == IR_SENTINEL {
        num_partitions -= 1;
    }
    if num_partitions == 0 {
        return None;
    }
    Some(&ir_slice[..num_partitions * FFT_SIZE])
}

/// A mono 1024-sample convolution stream in the form `LARP_DSP_FFT` picked.
pub(super) enum Convolution {
    /// The 1024-point real FFT (the default).
    RealFft(ConvolutionState),
    /// `LARP_DSP_FFT=0`: the 2048-point complex FFT used before.
    Complex(ComplexConvolution),
}

impl Convolution {
    pub(super) fn from_desc(desc: &StreamDesc, real_fft: bool) -> Option<Self> {
        if real_fft {
            ConvolutionState::from_desc(desc).map(Self::RealFft)
        } else {
            title_ir(desc).map(|ir| Self::Complex(ComplexConvolution::new(ir)))
        }
    }

    pub(super) fn process(&mut self, input: &[f32], output: &mut [f32], gains: [f32; 2]) {
        match self {
            Self::RealFft(conv) => conv.process(input, output, gains),
            Self::Complex(conv) => conv.process(input, output, gains),
        }
    }
}

pub(super) struct ConvolutionState {
    ir_partitions: Vec<Spectrum>,
    num_partitions: usize,
    ring: Vec<Spectrum>,
    ring_head: usize,
    fft_buf: Box<Spectrum>,
}

impl ConvolutionState {
    /// Parses a partitioned frequency-domain IR for mono 1024-sample convolution.
    pub(super) fn from_desc(desc: &StreamDesc) -> Option<Self> {
        let ir_slice = title_ir(desc)?;
        let num_partitions = ir_slice.len() / FFT_SIZE;
        let mut ir_partitions = Vec::with_capacity(num_partitions);
        for p in 0..num_partitions {
            let part = &ir_slice[p * FFT_SIZE..(p + 1) * FFT_SIZE];
            let mut spec = Spectrum::ZERO;
            for b in 0..HALF_BINS {
                spec.re[b] = part[2 * b];
                spec.im[b] = part[2 * b + 1];
            }
            ir_partitions.push(spec);
        }
        Some(Self {
            ir_partitions,
            num_partitions,
            ring: vec![Spectrum::ZERO; num_partitions],
            ring_head: 0,
            fft_buf: Box::new(Spectrum::ZERO),
        })
    }

    // Out of line, so a CPU profile names the form that ran.
    #[inline(never)]
    pub(super) fn process(&mut self, input: &[f32], output: &mut [f32], gains: [f32; 2]) {
        let input: &[f32; BLOCK_SIZE] = input[..BLOCK_SIZE].try_into().unwrap();
        let output: &mut [f32; BLOCK_SIZE] = (&mut output[..BLOCK_SIZE]).try_into().unwrap();

        // A sample that is not finite is silence: once in the spectra ring
        // it would turn every output sample to NaN for as many blocks as the
        // response has partitions.
        let mut clean = [0.0f32; BLOCK_SIZE];
        for (c, &s) in clean.iter_mut().zip(input) {
            *c = if s.is_finite() { s } else { 0.0 };
        }
        let plan = fft_plan();
        pack_zero_padded_input(&clean, &mut self.fft_buf, plan);
        fft1024::<false, true>(&mut self.fft_buf, plan);
        r2c_unpack(&self.fft_buf, &mut self.ring[self.ring_head], plan);

        let n = self.num_partitions;
        let head = self.ring_head;
        {
            let x0 = &self.ring[head];
            let h0 = &self.ir_partitions[0];
            for b in 0..HALF_BINS {
                self.fft_buf.re[b] = x0.re[b] * h0.re[b] - x0.im[b] * h0.im[b];
                self.fft_buf.im[b] = x0.re[b] * h0.im[b] + x0.im[b] * h0.re[b];
            }
        }
        for k in 1..n {
            let x_part = &self.ring[ring_slot(head, n, k)];
            let ir_part = &self.ir_partitions[k];
            for b in 0..HALF_BINS {
                self.fft_buf.re[b] += x_part.re[b] * ir_part.re[b] - x_part.im[b] * ir_part.im[b];
                self.fft_buf.im[b] += x_part.re[b] * ir_part.im[b] + x_part.im[b] * ir_part.re[b];
            }
        }
        self.ring_head = ring_next(head, n);

        c2r_pack(&mut self.fft_buf, plan);
        bit_reverse_swap(&mut self.fft_buf, plan);
        fft1024::<true, false>(&mut self.fft_buf, plan);

        let gain_start = gains[0];
        let gain_step = (gains[1] - gains[0]) / (BLOCK_SIZE as f32);
        for j in 0..CFFT_HALF {
            let i0 = 2 * j;
            let i1 = i0 + 1;
            let g0 = gain_start + gain_step * (i0 as f32);
            let g1 = gain_start + gain_step * (i1 as f32);
            output[i0] = self.fft_buf.re[CFFT_HALF + j] * IFFT_SCALE * g0;
            output[i1] = self.fft_buf.im[CFFT_HALF + j] * IFFT_SCALE * g1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::dsp::complex::fft as complex_fft;
    use crate::modules::dsp::test_desc;

    #[test]
    fn convolution_bin_scale_and_gain_ramp() {
        let mut ir = vec![0.0f32; FFT_SIZE];
        ir[2 * 4] = 1.0;

        let desc = test_desc(CONVOLUTION, BLOCK_SIZE as u32, 1, &ir);
        let mut conv = ConvolutionState::from_desc(&desc).expect("mono 1024 convolution");

        let mut input = vec![0.0f32; BLOCK_SIZE];
        input[0] = 1.0;
        let mut output = vec![0.0f32; BLOCK_SIZE];

        conv.process(&input, &mut output, [0.25, 0.75]);

        for (i, &sample) in output.iter().enumerate() {
            let n = (BLOCK_SIZE + i) as f32;
            let gain = 0.25 + 0.5 * (i as f32 / BLOCK_SIZE as f32);
            let expected = 2.0
                * (2.0 * std::f32::consts::PI * 4.0 * n / FFT_SIZE as f32).cos()
                * IFFT_SCALE
                * gain;
            assert!(
                (sample - expected).abs() < 1e-5,
                "sample {i}: got {sample}, expected {expected}"
            );
        }
    }

    #[test]
    fn ir_sentinel_skips_final_partition() {
        let mut ir = vec![0.0f32; 2 * FFT_SIZE];
        ir[FFT_SIZE] = f32::from_bits(IR_SENTINEL);
        ir[FFT_SIZE + 2 * 4] = 1.0;

        let desc = test_desc(CONVOLUTION, BLOCK_SIZE as u32, 1, &ir);
        let mut conv = ConvolutionState::from_desc(&desc).expect("1 valid partition remains");
        assert_eq!(conv.num_partitions, 1);

        let mut impulse = vec![0.0f32; BLOCK_SIZE];
        impulse[0] = 1.0;
        let zeros = vec![0.0f32; BLOCK_SIZE];
        let mut output = vec![1.0f32; BLOCK_SIZE];

        conv.process(&impulse, &mut output, [1.0, 1.0]);
        assert!(output.iter().all(|&s| s.abs() < 1e-6));

        conv.process(&zeros, &mut output, [1.0, 1.0]);
        assert!(output.iter().all(|&s| s.abs() < 1e-6));

        let mut only_sentinel = vec![0.0f32; FFT_SIZE];
        only_sentinel[0] = f32::from_bits(IR_SENTINEL);
        let empty_desc = test_desc(CONVOLUTION, BLOCK_SIZE as u32, 1, &only_sentinel);
        assert!(ConvolutionState::from_desc(&empty_desc).is_none());
    }

    #[test]
    fn non_finite_input_is_silence() {
        let mut ir = vec![0.0f32; 2 * FFT_SIZE];
        ir[2 * 4] = 1.0;
        ir[FFT_SIZE + 2 * 7] = 0.5;
        let desc = test_desc(CONVOLUTION, BLOCK_SIZE as u32, 1, &ir);
        let mut dirty = ConvolutionState::from_desc(&desc).unwrap();
        let mut clean = ConvolutionState::from_desc(&desc).unwrap();

        let mut input = vec![0.0f32; BLOCK_SIZE];
        input[0] = 1.0;
        input[100] = 0.25;
        let mut bad = input.clone();
        bad[7] = f32::NAN;
        bad[8] = f32::INFINITY;
        bad[9] = f32::NEG_INFINITY;
        let zeros = vec![0.0f32; BLOCK_SIZE];
        let (mut a, mut b) = (vec![0.0f32; BLOCK_SIZE], vec![0.0f32; BLOCK_SIZE]);
        // The block itself, then the blocks it stays in (the ring, for the
        // second partition).
        let blocks = [
            (&bad, &input),
            (&zeros, &zeros),
            (&zeros, &zeros),
            (&zeros, &zeros),
        ];
        for (block, (d, c)) in blocks.into_iter().enumerate() {
            dirty.process(d, &mut a, [1.0, 1.0]);
            clean.process(c, &mut b, [1.0, 1.0]);
            assert!(a.iter().all(|s| s.is_finite()), "block {block}: not finite");
            assert_eq!(a, b, "block {block}");
        }
    }

    #[test]
    fn spectrum_ring_delays_by_partition() {
        let mut ir = vec![0.0f32; 2 * FFT_SIZE];
        ir[FFT_SIZE + 2 * 4] = 1.0;

        let desc = test_desc(CONVOLUTION, BLOCK_SIZE as u32, 1, &ir);
        let mut conv = ConvolutionState::from_desc(&desc).expect("2-partition convolution");

        let mut impulse = vec![0.0f32; BLOCK_SIZE];
        impulse[0] = 1.0;
        let zeros = vec![0.0f32; BLOCK_SIZE];
        let mut output = vec![0.0f32; BLOCK_SIZE];

        conv.process(&impulse, &mut output, [1.0, 1.0]);
        assert!(output.iter().all(|&s| s.abs() < 1e-6));

        conv.process(&zeros, &mut output, [1.0, 1.0]);
        for (i, &sample) in output.iter().enumerate() {
            let n = (BLOCK_SIZE + i) as f32;
            let expected =
                2.0 * (2.0 * std::f32::consts::PI * 4.0 * n / FFT_SIZE as f32).cos() * IFFT_SCALE;
            assert!(
                (sample - expected).abs() < 1e-5,
                "delayed sample {i}: got {sample}, expected {expected}"
            );
        }

        conv.process(&zeros, &mut output, [1.0, 1.0]);
        assert!(output.iter().all(|&s| s.abs() < 1e-6));
    }

    fn next_rand_f32(state: &mut u64) -> f32 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        ((*state >> 40) as f32) * (2.0 / 16_777_216.0) - 1.0
    }

    fn make_random_ir(num_partitions: usize, seed: u64) -> Vec<f32> {
        let mut rng = seed;
        let mut ir = vec![0.0f32; num_partitions * FFT_SIZE];
        let scale = 1.0 / (num_partitions as f32).sqrt();
        for x in &mut ir {
            *x = next_rand_f32(&mut rng) * scale;
        }
        // Keep the sentinel slot distinct from IR_SENTINEL.
        if ir[(num_partitions - 1) * FFT_SIZE].to_bits() == IR_SENTINEL {
            ir[(num_partitions - 1) * FFT_SIZE] = 0.0;
        }
        ir
    }

    #[test]
    fn real_fft_matches_reference_across_signals_and_partitions() {
        let gain_schedule = [
            [1.0f32, 1.0],
            [0.25, 0.75],
            [1.0, 0.0],
            [0.0, 1.0],
            [-0.5, 1.25],
        ];
        let mut rng = 0x1234_5678_9ABC_DEF0_u64;
        let (mut worst_abs, mut worst_rel) = (0.0f32, 0.0f32);

        for &num_partitions in &[1usize, 2, 3, 5, 8, 13, 64, 257] {
            let ir = make_random_ir(num_partitions, 0xA5A5_0000 + num_partitions as u64);
            let desc = test_desc(CONVOLUTION, BLOCK_SIZE as u32, 1, &ir);

            let mut ref_conv = ComplexConvolution::new(&ir);
            let mut conv = ConvolutionState::from_desc(&desc).expect("scalar convolution state");

            let blocks = if num_partitions <= 13 {
                num_partitions * 3 + 3
            } else {
                num_partitions + 8
            };
            let mut input = vec![0.0f32; BLOCK_SIZE];
            let mut ref_out = vec![0.0f32; BLOCK_SIZE];
            let mut out = vec![0.0f32; BLOCK_SIZE];

            for block in 0..blocks {
                match block {
                    0 => {
                        input.fill(0.0);
                        input[0] = 1.0;
                    }
                    1 => input.fill(1.0), // DC
                    2 => {
                        for (i, s) in input.iter_mut().enumerate() {
                            *s = if i.is_multiple_of(2) { 1.0 } else { -1.0 }; // Nyquist
                        }
                    }
                    3 => {
                        for (i, s) in input.iter_mut().enumerate() {
                            let theta =
                                2.0 * std::f32::consts::PI * 512.0 * (i as f32) / (FFT_SIZE as f32);
                            *s = theta.cos();
                        }
                    }
                    4 => {
                        for (i, s) in input.iter_mut().enumerate() {
                            let theta = 2.0 * std::f32::consts::PI * 1023.0 * (i as f32)
                                / (FFT_SIZE as f32);
                            *s = theta.cos();
                        }
                    }
                    _ => {
                        for s in input.iter_mut() {
                            *s = next_rand_f32(&mut rng);
                        }
                    }
                }

                let gains = gain_schedule[block % gain_schedule.len()];
                ref_conv.process(&input, &mut ref_out, gains);
                conv.process(&input, &mut out, gains);

                let max_err = ref_out
                    .iter()
                    .zip(out.iter())
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0f32, f32::max);
                let peak = ref_out.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-6);
                assert!(
                    max_err / peak < 1e-4,
                    "{num_partitions} partitions: {max_err} against {peak} (block {block})"
                );
                worst_abs = worst_abs.max(max_err);
                worst_rel = worst_rel.max(max_err / peak);
            }
        }
        eprintln!(
            "real FFT against the complex FFT: largest difference {worst_abs:.3e}, \
             {worst_rel:.3e} of its block's peak"
        );
    }

    #[test]
    fn switch_picks_the_form_and_the_complex_form_is_the_old_code() {
        // Three partitions, then the sentinel partition both forms leave out.
        let mut ir = make_random_ir(3, 0x0F0F_0000);
        ir.resize(4 * FFT_SIZE, 0.0);
        ir[3 * FFT_SIZE] = f32::from_bits(IR_SENTINEL);
        let desc = test_desc(CONVOLUTION, BLOCK_SIZE as u32, 1, &ir);

        let mut real = Convolution::from_desc(&desc, true).expect("real-FFT form");
        let mut complex = Convolution::from_desc(&desc, false).expect("complex-FFT form");
        assert!(matches!(&real, Convolution::RealFft(c) if c.num_partitions == 3));
        assert!(matches!(&complex, Convolution::Complex(_)));
        let mut new = ConvolutionState::from_desc(&desc).unwrap();
        let mut old = ComplexConvolution::new(&ir[..3 * FFT_SIZE]);

        let mut rng = 0x2468_ACE0_1357_9BDF_u64;
        let mut input = [0.0f32; BLOCK_SIZE];
        let mut outs = [[0.0f32; BLOCK_SIZE]; 4];
        for _ in 0..8 {
            for s in &mut input {
                *s = next_rand_f32(&mut rng);
            }
            let [real_out, new_out, complex_out, old_out] = &mut outs;
            real.process(&input, real_out, [0.5, 1.0]);
            new.process(&input, new_out, [0.5, 1.0]);
            complex.process(&input, complex_out, [0.5, 1.0]);
            old.process(&input, old_out, [0.5, 1.0]);
            assert_eq!(outs[0], outs[1]);
            assert_eq!(outs[2], outs[3]);
        }
    }

    #[test]
    fn multi_partition_wrap_matches_reference() {
        let mut re = [0.0f32; FFT_SIZE];
        let mut im = [0.0f32; FFT_SIZE];
        let orig_re: [f32; FFT_SIZE] = std::array::from_fn(|i| ((i * 17) as f32 * 0.031).sin());
        let orig_im: [f32; FFT_SIZE] =
            std::array::from_fn(|i| ((i * 11) as f32 * 0.019).cos() * 0.5);
        re.copy_from_slice(&orig_re);
        im.copy_from_slice(&orig_im);
        complex_fft(&mut re, &mut im, false);
        complex_fft(&mut re, &mut im, true);
        let inv_n = 1.0 / (FFT_SIZE as f32);
        for i in 0..FFT_SIZE {
            let err_re = (re[i] * inv_n - orig_re[i]).abs();
            let err_im = (im[i] * inv_n - orig_im[i]).abs();
            assert!(
                err_re < 1e-4 && err_im < 1e-4,
                "complex_fft roundtrip mismatch at {i}: {err_re}, {err_im}"
            );
        }

        // 3 partitions: process 5 blocks so ring_head wraps completely twice.
        let partitions = 3usize;
        let ir: Vec<f32> = (0..partitions * FFT_SIZE)
            .map(|i| ((i % 97) as f32 - 48.0) * 0.002)
            .collect();
        let desc = test_desc(CONVOLUTION, BLOCK_SIZE as u32, 1, &ir);
        let mut conv = ConvolutionState::from_desc(&desc).expect("3-partition convolution");

        let mut ref_ring_re = vec![0.0f32; partitions * HALF_BINS];
        let mut ref_ring_im = vec![0.0f32; partitions * HALF_BINS];
        for step in 0..5usize {
            let input: Vec<f32> = (0..BLOCK_SIZE)
                .map(|i| (((step * BLOCK_SIZE + i) as f32) * 0.07).sin() * 0.5)
                .collect();
            let mut got = vec![0.0f32; BLOCK_SIZE];
            conv.process(&input, &mut got, [0.5, 1.0]);

            let mut x_re = [0.0f32; FFT_SIZE];
            let mut x_im = [0.0f32; FFT_SIZE];
            x_re[..BLOCK_SIZE].copy_from_slice(&input);
            complex_fft(&mut x_re, &mut x_im, false);
            let head = step % partitions;
            ref_ring_re[head * HALF_BINS..(head + 1) * HALF_BINS]
                .copy_from_slice(&x_re[..HALF_BINS]);
            ref_ring_im[head * HALF_BINS..(head + 1) * HALF_BINS]
                .copy_from_slice(&x_im[..HALF_BINS]);

            x_re.fill(0.0);
            x_im.fill(0.0);
            for k in 0..partitions {
                let slot = ring_slot(head, partitions, k);
                for b in 0..HALF_BINS {
                    let xr = ref_ring_re[slot * HALF_BINS + b];
                    let xi = ref_ring_im[slot * HALF_BINS + b];
                    let ir_re = ir[k * FFT_SIZE + 2 * b];
                    let ir_im = ir[k * FFT_SIZE + 2 * b + 1];
                    x_re[b] += xr * ir_re - xi * ir_im;
                    x_im[b] += xr * ir_im + xi * ir_re;
                }
            }
            for b in 1..HALF_BINS {
                x_re[FFT_SIZE - b] = x_re[b];
                x_im[FFT_SIZE - b] = -x_im[b];
            }
            complex_fft(&mut x_re, &mut x_im, true);
            for (i, &sample) in got.iter().enumerate() {
                let gain = 0.5 + 0.5 * (i as f32 / BLOCK_SIZE as f32);
                let expected = x_re[BLOCK_SIZE + i] * IFFT_SCALE * gain;
                assert!(
                    (sample - expected).abs() < 1e-4,
                    "step {step} sample {i}: got {sample}, expected {expected}"
                );
            }
        }
    }

    #[test]
    fn transient_nan_input_clears_after_num_partitions_blocks() {
        let mut rng = 0x55AA_1234_8765_4321_u64;
        for &num_partitions in &[1usize, 2, 7] {
            let ir = make_random_ir(num_partitions, 0x7777_0000 + num_partitions as u64);
            let desc = test_desc(CONVOLUTION, BLOCK_SIZE as u32, 1, &ir);
            let mut ref_conv = ComplexConvolution::new(&ir);
            let mut conv = ConvolutionState::from_desc(&desc).expect("scalar convolution state");

            let mut clean = [0.0f32; BLOCK_SIZE];
            for s in &mut clean {
                *s = next_rand_f32(&mut rng);
            }
            let zeros = [0.0f32; BLOCK_SIZE];
            let mut ref_out = [0.0f32; BLOCK_SIZE];
            let mut out = [0.0f32; BLOCK_SIZE];

            ref_conv.process(&clean, &mut ref_out, [1.0, 1.0]);
            conv.process(&clean, &mut out, [1.0, 1.0]);

            let mut nan_block = clean;
            nan_block[0] = f32::NAN;
            nan_block[511] = f32::NAN;
            nan_block[1023] = f32::NAN;
            ref_conv.process(&zeros, &mut ref_out, [0.5, 0.75]);
            conv.process(&nan_block, &mut out, [0.5, 0.75]);

            for _ in 0..num_partitions {
                for s in &mut clean {
                    *s = next_rand_f32(&mut rng);
                }
                ref_conv.process(&clean, &mut ref_out, [0.25, 0.9]);
                conv.process(&clean, &mut out, [0.25, 0.9]);
            }

            for spec in &conv.ring {
                assert!(spec.re.iter().all(|x| x.is_finite()));
                assert!(spec.im.iter().all(|x| x.is_finite()));
            }
            assert!(out.iter().all(|x| x.is_finite()));
            let max_err = ref_out
                .iter()
                .zip(out.iter())
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max);
            let peak = ref_out.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-6);
            assert!(
                max_err / peak < 1e-4,
                "NaN recovery mismatch (partitions={num_partitions}): {max_err} against {peak}"
            );
        }
    }

    fn median5(mut vals: [f64; 5]) -> f64 {
        vals.sort_by(f64::total_cmp);
        vals[2]
    }

    #[test]
    #[ignore = "microbenchmark: run in --release with -- --ignored --nocapture"]
    fn bench_convolution_us_per_block() {
        const ROUNDS: usize = 5;

        let mut rng = 0xCAFE_BABE_1234_5678_u64;
        let mut input = [0.0f32; BLOCK_SIZE];
        for s in &mut input {
            *s = next_rand_f32(&mut rng);
        }
        let mut output = [0.0f32; BLOCK_SIZE];
        let gains = [0.5f32, 0.95];

        for &num_partitions in &[1usize, 8, 32, 64, 128, 256] {
            let ir = make_random_ir(num_partitions, 0xBEEF_0000 + num_partitions as u64);
            let desc = test_desc(CONVOLUTION, BLOCK_SIZE as u32, 1, &ir);
            let mut ref_conv = ComplexConvolution::new(&ir);
            let mut scalar_conv = ConvolutionState::from_desc(&desc).unwrap();

            let iters = match num_partitions {
                1 => 20_000,
                8 => 10_000,
                32 | 64 => 4_000,
                _ => 1_000,
            };

            for _ in 0..200 {
                ref_conv.process(&input, &mut output, gains);
                scalar_conv.process(&input, &mut output, gains);
            }

            let mut ref_rounds = [0.0f64; ROUNDS];
            let mut scalar_rounds = [0.0f64; ROUNDS];

            for round in 0..ROUNDS {
                let t0 = std::time::Instant::now();
                for _ in 0..iters {
                    ref_conv.process(std::hint::black_box(&input), &mut output, gains);
                    std::hint::black_box(output[0]);
                }
                let ref_us = t0.elapsed().as_secs_f64() * 1e6 / (iters as f64);

                let t1 = std::time::Instant::now();
                for _ in 0..iters {
                    scalar_conv.process(std::hint::black_box(&input), &mut output, gains);
                    std::hint::black_box(output[0]);
                }
                let scalar_us = t1.elapsed().as_secs_f64() * 1e6 / (iters as f64);

                ref_rounds[round] = ref_us;
                scalar_rounds[round] = scalar_us;
                eprintln!(
                    "partitions={num_partitions:3} round {}/{ROUNDS}: complex_2048={ref_us:7.2} us/blk, real_1024={scalar_us:7.2} us/blk ({:.2}x)",
                    round + 1,
                    ref_us / scalar_us
                );
            }

            let ref_med = median5(ref_rounds);
            let scalar_med = median5(scalar_rounds);
            let per_sample = 1e3 / BLOCK_SIZE as f64;
            eprintln!(
                "partitions={num_partitions:3} median ({ROUNDS} alternating rounds): complex_2048={ref_med:7.2} us/blk ({:.1} ns/sample), real_1024={scalar_med:7.2} us/blk ({:.1} ns/sample) (speedup={:.2}x)",
                ref_med * per_sample,
                scalar_med * per_sample,
                ref_med / scalar_med
            );
        }
    }
}
