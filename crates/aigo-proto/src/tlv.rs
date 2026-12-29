//! Data-plane `DataFrameTLV` packet encoder, parser, and reassembler.

use alloc::vec::Vec;

use crate::constants::{
    HID_PAYLOAD_LEN, TLV_HEADER_LEN, TLV_MAX_CHUNK_LEN, TLV_TAG, TLV_VALUE_HEADER_LEN,
};
use crate::error::ProtoError;

/// Borrowed view of a parsed `DataFrameTLV` packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataFrameTlvPacket<'a> {
    pub seq_sec: u8,
    pub total_blocks: u16,
    pub block_index: u16,
    pub media_type: u8,
    pub chunk: &'a [u8],
}

/// Encodes a JPEG image into a sequence of 1024-byte `DataFrameTLV` HID payloads.
///
/// Layout per packet (no `0x5A` wrapper, no escaping, no checksum):
/// - `[0]`      `0x5C` tag
/// - `[1..3]`   `length = (21 + chunk_len) as u16 BE` (1021 = `0x03FD` for full chunk)
/// - `[3]`      `seq_sec` (0..59 wall-clock seconds)
/// - `[4..6]`   `total_blocks` (`u16 BE`, `ceil(jpeg.len() / 1000)`)
/// - `[6..8]`   `block_index` (`u16 BE`, `0..total_blocks`)
/// - `[8]`      `media_type` (`0x01` for realtime JPEG frame)
/// - `[9..24]`  15 zero reserved bytes
/// - `[24..]`   JPEG chunk bytes (up to 1000 bytes), zero-padded to 1024
pub fn iter_tlv_packets(
    jpeg: &[u8],
    seq_sec: u8,
    media_type: u8,
) -> Result<impl ExactSizeIterator<Item = [u8; HID_PAYLOAD_LEN]> + '_, ProtoError> {
    if jpeg.is_empty() {
        return Err(ProtoError::EmptyImage);
    }

    let total_blocks_usize = jpeg.len().div_ceil(TLV_MAX_CHUNK_LEN);
    let total_blocks =
        u16::try_from(total_blocks_usize).map_err(|_| ProtoError::PayloadTooLarge {
            size: jpeg.len(),
            max: u16::MAX as usize * TLV_MAX_CHUNK_LEN,
        })?;

    Ok(jpeg
        .chunks(TLV_MAX_CHUNK_LEN)
        .enumerate()
        .map(move |(block_index, chunk)| {
            let mut pkt = [0u8; HID_PAYLOAD_LEN];
            let tlv_len = (TLV_VALUE_HEADER_LEN + chunk.len()) as u16;
            pkt[0] = TLV_TAG;
            pkt[1..3].copy_from_slice(&tlv_len.to_be_bytes());
            pkt[3] = seq_sec;
            pkt[4..6].copy_from_slice(&total_blocks.to_be_bytes());
            pkt[6..8].copy_from_slice(&(block_index as u16).to_be_bytes());
            pkt[8] = media_type;
            // bytes [9..24] remain 0x00 (reserved)
            pkt[TLV_HEADER_LEN..TLV_HEADER_LEN + chunk.len()].copy_from_slice(chunk);
            pkt
        }))
}

/// Compatibility helper for callers requiring ownership of the entire sequence.
pub fn encode_tlv_packets(
    jpeg: &[u8],
    seq_sec: u8,
    media_type: u8,
) -> Result<Vec<[u8; HID_PAYLOAD_LEN]>, ProtoError> {
    Ok(iter_tlv_packets(jpeg, seq_sec, media_type)?.collect())
}

/// Parses a single `DataFrameTLV` packet slice (typically 1024 bytes).
pub fn parse_tlv_packet(packet: &[u8]) -> Result<DataFrameTlvPacket<'_>, ProtoError> {
    if packet.len() < TLV_HEADER_LEN {
        return Err(ProtoError::FrameTooShort {
            actual: packet.len(),
            min: TLV_HEADER_LEN,
        });
    }
    if packet[0] != TLV_TAG {
        return Err(ProtoError::InvalidTlvTag(packet[0]));
    }

    let declared_len = u16::from_be_bytes([packet[1], packet[2]]) as usize;
    if declared_len < TLV_VALUE_HEADER_LEN {
        return Err(ProtoError::InvalidTlvLength {
            declared: declared_len,
            chunk_len: 0,
        });
    }
    let chunk_len = declared_len - TLV_VALUE_HEADER_LEN;
    if chunk_len > TLV_MAX_CHUNK_LEN || TLV_HEADER_LEN + chunk_len > packet.len() {
        return Err(ProtoError::InvalidTlvLength {
            declared: declared_len,
            chunk_len,
        });
    }

    let seq_sec = packet[3];
    let total_blocks = u16::from_be_bytes([packet[4], packet[5]]);
    let block_index = u16::from_be_bytes([packet[6], packet[7]]);
    let media_type = packet[8];

    if total_blocks == 0 || block_index >= total_blocks {
        return Err(ProtoError::InvalidTlvBlockIndex);
    }

    Ok(DataFrameTlvPacket {
        seq_sec,
        total_blocks,
        block_index,
        media_type,
        chunk: &packet[TLV_HEADER_LEN..TLV_HEADER_LEN + chunk_len],
    })
}

/// Stateful reassembler that reconstructs complete JPEG frames from sequential TLV packets.
#[derive(Debug, Default)]
pub struct DataFrameTlvReassembler {
    seq_sec: u8,
    total_blocks: u16,
    next_block: u16,
    buffer: Vec<u8>,
}

impl DataFrameTlvReassembler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Clears any partially assembled frame state.
    pub fn reset(&mut self) {
        self.seq_sec = 0;
        self.total_blocks = 0;
        self.next_block = 0;
        self.buffer.clear();
    }

    /// Feeds one raw TLV packet. Returns `Ok(Some(jpeg_bytes))` when the final block completes a frame.
    pub fn push_raw(&mut self, raw: &[u8]) -> Result<Option<Vec<u8>>, ProtoError> {
        let pkt = parse_tlv_packet(raw)?;
        self.push_packet(pkt)
    }

    /// Feeds one parsed TLV packet. Returns `Ok(Some(jpeg_bytes))` when the final block completes a frame.
    pub fn push_packet(
        &mut self,
        pkt: DataFrameTlvPacket<'_>,
    ) -> Result<Option<Vec<u8>>, ProtoError> {
        if pkt.block_index == 0 {
            self.seq_sec = pkt.seq_sec;
            self.total_blocks = pkt.total_blocks;
            self.next_block = 0;
            self.buffer.clear();
            self.buffer
                .reserve(pkt.total_blocks as usize * TLV_MAX_CHUNK_LEN);
        } else if pkt.seq_sec != self.seq_sec
            || pkt.total_blocks != self.total_blocks
            || pkt.block_index != self.next_block
        {
            self.reset();
            return Err(ProtoError::InvalidTlvBlockIndex);
        }

        self.buffer.extend_from_slice(pkt.chunk);
        self.next_block += 1;

        if self.next_block == self.total_blocks {
            let finished = core::mem::take(&mut self.buffer);
            self.reset();
            Ok(Some(finished))
        } else {
            Ok(None)
        }
    }
}
