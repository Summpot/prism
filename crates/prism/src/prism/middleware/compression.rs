//! Codec implementations and the Prism compression imports for guest modules.

use super::{HostEnv, MAX_DECOMPRESSED_BYTES, MAX_WASM_MEMORY_BYTES};
use std::io::{Read, Write};
use wasmtime::{Caller, Memory};

/// Standalone Deflate/Zlib decompress helper (Zlib RFC 1950 with raw Deflate RFC 1951 fallback)
/// with safe upper bound.
pub fn deflate_decompress(input: &[u8]) -> Result<Vec<u8>, i32> {
    deflate_decompress_with_limit(input, MAX_DECOMPRESSED_BYTES)
}

/// Standalone Deflate/Zlib decompress helper with explicit limit.
pub fn deflate_decompress_with_limit(input: &[u8], limit: usize) -> Result<Vec<u8>, i32> {
    if input.is_empty() {
        return Ok(Vec::new());
    }
    match miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(input, limit) {
        Ok(out) => Ok(out),
        Err(_) => match miniz_oxide::inflate::decompress_to_vec_with_limit(input, limit) {
            Ok(out) => Ok(out),
            Err(_) => Err(-2),
        },
    }
}

/// Standalone Deflate/Zlib compress helper (Zlib RFC 1950).
pub fn deflate_compress(input: &[u8], level: i32) -> Result<Vec<u8>, i32> {
    let lvl = level.clamp(0, 10) as u8;
    Ok(miniz_oxide::deflate::compress_to_vec_zlib(input, lvl))
}

/// Standalone LZ4 decompress helper with optional output buffer limit for raw blocks.
///
/// Detection order:
/// 1. LZ4 Frame format (magic `0x184D2204` or legacy `0x184C2102`).
/// 2. Prepended-size block format (4-byte little-endian uncompressed length).
/// 3. Raw block format decompressed into a preallocated buffer when `max_output_size` is provided.
pub fn lz4_decompress_with_limit(
    input: &[u8],
    max_output_size: Option<usize>,
) -> Result<Vec<u8>, i32> {
    if input.is_empty() {
        return Ok(Vec::new());
    }

    // 1. Try standard or legacy LZ4 Frame format:
    if input.len() >= 4
        && (input.starts_with(&[0x04, 0x22, 0x4D, 0x18])
            || input.starts_with(&[0x02, 0x21, 0x4C, 0x18]))
    {
        let decoder = lz4_flex::frame::FrameDecoder::new(input);
        let mut limited = Read::take(decoder, (MAX_DECOMPRESSED_BYTES + 1) as u64);
        let mut decompressed = Vec::new();
        if limited.read_to_end(&mut decompressed).is_ok() {
            if decompressed.len() > MAX_DECOMPRESSED_BYTES {
                return Err(-2);
            }
            return Ok(decompressed);
        }
    }

    // 2. Try size-prepended block format (4-byte LE uncompressed length prefix)
    if input.len() >= 4 {
        let uncompressed_len =
            u32::from_le_bytes([input[0], input[1], input[2], input[3]]) as usize;
        if uncompressed_len <= MAX_DECOMPRESSED_BYTES {
            if let Ok(decompressed) = lz4_flex::block::decompress_size_prepended(input) {
                return Ok(decompressed);
            }
        }
    }

    // 3. Try raw block decompression if max_output_size is provided and > 0
    if let Some(max_len) = max_output_size {
        let bounded_len = max_len.min(MAX_DECOMPRESSED_BYTES);
        if bounded_len > 0 {
            let mut out = vec![0u8; bounded_len];
            if let Ok(written) = lz4_flex::block::decompress_into(input, &mut out) {
                out.truncate(written);
                return Ok(out);
            }
        }
    }

    Err(-2)
}

/// Standalone LZ4 decompress helper (supports Frame format and size-prepended block format).
#[allow(dead_code)]
pub fn lz4_decompress(input: &[u8]) -> Result<Vec<u8>, i32> {
    lz4_decompress_with_limit(input, None)
}

/// Standalone LZ4 compress helper.
///
/// Modes:
/// - `0` (default): Raw block format without header.
/// - `1`: Block format with 4-byte LE uncompressed size prefix (`compress_prepend_size`).
/// - `2`: Standard LZ4 Frame format with header descriptor and checksum.
pub fn lz4_compress(input: &[u8], mode: i32) -> Result<Vec<u8>, i32> {
    match mode {
        1 => Ok(lz4_flex::block::compress_prepend_size(input)),
        2 => {
            let mut encoder = lz4_flex::frame::FrameEncoder::new(Vec::new());
            if encoder.write_all(input).is_err() {
                return Err(-2);
            }
            match encoder.finish() {
                Ok(out) => Ok(out),
                Err(_) => Err(-2),
            }
        }
        _ => Ok(lz4_flex::block::compress(input)),
    }
}

// The codec consumes a bounded slice before we touch the destination. Source
// and destination may overlap. No guest call or memory growth occurs here.
fn guest_input<'a>(
    caller: &'a mut Caller<'_, HostEnv>,
    ptr: i32,
    len: i32,
) -> Option<(Memory, &'a [u8])> {
    let start = usize::try_from(ptr).ok()?;
    let size = usize::try_from(len).ok()?;
    if size > MAX_DECOMPRESSED_BYTES {
        return None;
    }
    let memory = caller.get_export("memory")?.into_memory()?;
    let bytes = memory.data(&*caller).get(start..start.checked_add(size)?)?;
    Some((memory, bytes))
}

fn compress(
    mut caller: Caller<'_, HostEnv>,
    in_ptr: i32,
    in_len: i32,
    out_ptr: i32,
    out_max_len: i32,
    encode: impl FnOnce(&[u8]) -> Result<Vec<u8>, i32>,
) -> i32 {
    if out_ptr < 0 || out_max_len < 0 {
        return -1;
    }
    let Some((memory, input)) = guest_input(&mut caller, in_ptr, in_len) else {
        return -1;
    };
    let output = match encode(input) {
        Ok(bytes) => bytes,
        Err(code) => return code,
    };
    // Encoders always require an existing destination, even at capacity zero.
    if output.len() > out_max_len as usize
        || memory
            .write(&mut caller, out_ptr as usize, &output)
            .is_err()
    {
        return -3;
    }
    output.len() as i32
}

fn decompress(
    mut caller: Caller<'_, HostEnv>,
    in_ptr: i32,
    in_len: i32,
    out_ptr: i32,
    out_max_len: i32,
    decode: impl FnOnce(&[u8], usize) -> Result<Vec<u8>, i32>,
) -> i32 {
    if in_ptr < 0 || out_ptr < 0 || out_max_len < 0 {
        return -1;
    }
    if in_len == 0 {
        return 0;
    }
    let Some((memory, input)) = guest_input(&mut caller, in_ptr, in_len) else {
        return -1;
    };
    // A zero decoder capacity means the global limit. Framed LZ4 can return
    // more than the requested size, so check the actual output as well.
    let capacity = if out_max_len == 0 {
        MAX_DECOMPRESSED_BYTES
    } else {
        (out_max_len as usize).min(MAX_DECOMPRESSED_BYTES)
    };
    let output = match decode(input, capacity) {
        Ok(bytes) if bytes.len() <= capacity => bytes,
        Ok(_) => return -3,
        Err(code) => return code,
    };
    let end = (out_ptr as usize).saturating_add(output.len());
    let size = memory.data_size(&caller);
    if end > size {
        let pages = (end - size).div_ceil(65536);
        if end > MAX_WASM_MEMORY_BYTES || memory.grow(&mut caller, pages as u64).is_err() {
            return -3;
        }
    }
    if memory
        .write(&mut caller, out_ptr as usize, &output)
        .is_err()
    {
        return -3;
    }
    output.len() as i32
}

pub fn host_deflate_decompress(
    caller: Caller<'_, HostEnv>,
    in_ptr: i32,
    in_len: i32,
    out_ptr: i32,
    out_max_len: i32,
) -> i32 {
    decompress(
        caller,
        in_ptr,
        in_len,
        out_ptr,
        out_max_len,
        deflate_decompress_with_limit,
    )
}

pub fn host_deflate_compress(
    caller: Caller<'_, HostEnv>,
    in_ptr: i32,
    in_len: i32,
    out_ptr: i32,
    out_max_len: i32,
    level: i32,
) -> i32 {
    compress(caller, in_ptr, in_len, out_ptr, out_max_len, |bytes| {
        deflate_compress(bytes, level)
    })
}

pub fn host_lz4_decompress(
    caller: Caller<'_, HostEnv>,
    in_ptr: i32,
    in_len: i32,
    out_ptr: i32,
    out_max_len: i32,
) -> i32 {
    decompress(
        caller,
        in_ptr,
        in_len,
        out_ptr,
        out_max_len,
        |bytes, limit| lz4_decompress_with_limit(bytes, Some(limit)),
    )
}

pub fn host_lz4_compress(
    caller: Caller<'_, HostEnv>,
    in_ptr: i32,
    in_len: i32,
    out_ptr: i32,
    out_max_len: i32,
    mode: i32,
) -> i32 {
    compress(caller, in_ptr, in_len, out_ptr, out_max_len, |bytes| {
        lz4_compress(bytes, mode)
    })
}

pub fn host_lz4_block_decompress(
    caller: Caller<'_, HostEnv>,
    in_ptr: i32,
    in_len: i32,
    out_ptr: i32,
    out_max_len: i32,
) -> i32 {
    host_lz4_decompress(caller, in_ptr, in_len, out_ptr, out_max_len)
}

pub fn host_lz4_block_compress(
    caller: Caller<'_, HostEnv>,
    in_ptr: i32,
    in_len: i32,
    out_ptr: i32,
    out_max_len: i32,
) -> i32 {
    host_lz4_compress(caller, in_ptr, in_len, out_ptr, out_max_len, 0)
}

#[cfg(test)]
mod tests;
