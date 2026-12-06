pub mod archive;
pub mod audio;
mod crypto;
pub mod keys;
mod legacy;
pub mod protected_wav;
pub mod wav;

fn embed<const BITS: u32, const SAMPLES_PER_BYTE: usize>(
    samples: &mut [u8],
    payload: &[u8],
    sample_width: usize,
) {
    let mask = ((1u16 << BITS) - 1) as u8;
    for (pcm, &byte) in samples
        .chunks_exact_mut(SAMPLES_PER_BYTE * sample_width)
        .zip(payload)
    {
        for (group, sample) in pcm.iter_mut().step_by(sample_width).enumerate() {
            let shift = 8 - BITS * (group as u32 + 1);
            *sample = (*sample & !mask) | ((byte >> shift) & mask);
        }
    }
}

fn extract<const BITS: u32, const SAMPLES_PER_BYTE: usize>(
    samples: &[u8],
    payload: &mut [u8],
    sample_width: usize,
) {
    let mask = ((1u16 << BITS) - 1) as u8;
    for (pcm, byte) in samples
        .chunks_exact(SAMPLES_PER_BYTE * sample_width)
        .zip(payload)
    {
        let mut value = 0u16;
        for sample in pcm.iter().step_by(sample_width) {
            value = (value << BITS) | u16::from(sample & mask);
        }
        *byte = value as u8;
    }
}

fn valid_lengths(
    pcm_len: usize,
    data_len: usize,
    samples_per_byte: usize,
    sample_width: usize,
) -> bool {
    matches!(samples_per_byte, 1 | 2 | 4)
        && matches!(sample_width, 2 | 3)
        && data_len.checked_mul(samples_per_byte * sample_width) == Some(pcm_len)
}

fn extract_pcm(
    samples: &[u8],
    data: &mut [u8],
    samples_per_byte: usize,
    sample_width: usize,
) -> bool {
    if !valid_lengths(samples.len(), data.len(), samples_per_byte, sample_width) {
        return false;
    }
    match samples_per_byte {
        1 => extract::<8, 1>(samples, data, sample_width),
        2 => extract::<4, 2>(samples, data, sample_width),
        _ => extract::<2, 4>(samples, data, sample_width),
    }
    true
}

fn embed_pcm(
    samples: &mut [u8],
    data: &[u8],
    samples_per_byte: usize,
    sample_width: usize,
) -> bool {
    if !valid_lengths(samples.len(), data.len(), samples_per_byte, sample_width) {
        return false;
    }
    match samples_per_byte {
        1 => embed::<8, 1>(samples, data, sample_width),
        2 => embed::<4, 2>(samples, data, sample_width),
        _ => embed::<2, 4>(samples, data, sample_width),
    }
    true
}

pub mod messages;
