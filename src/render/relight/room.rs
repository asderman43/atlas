//! Buffers on the graphics card that grow, and what is put into and bound of them.

use std::num::NonZeroU64;

use bevy::render::{
    render_resource::{Buffer, BufferBinding, BufferDescriptor, BufferUsages, CommandEncoderDescriptor},
    renderer::{RenderDevice, RenderQueue},
};

/// A buffer made when first needed, and again when it is too small.
#[derive(Default)]
pub(super) struct Room {
    pub(super) buffer: Option<Buffer>,
    pub(super) size: u64,
}

impl Room {
    /// Makes it `size` bytes, if it isn't; what was in it is kept if `keep`.
    pub(super) fn resize(&mut self, size: u64, keep: bool, label: &str, usage: BufferUsages, device: &RenderDevice, queue: &RenderQueue) {
        if self.size == size {
            return;
        }
        let new = (size > 0).then(|| device.create_buffer(&BufferDescriptor { label: Some(label), size, usage: usage | BufferUsages::COPY_DST | BufferUsages::COPY_SRC, mapped_at_creation: false }));
        if let (Some(old), Some(new), true) = (&self.buffer, &new, keep) {
            let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor { label: Some(label) });
            encoder.copy_buffer_to_buffer(old, 0, new, 0, self.size.min(size));
            // At once: what is written to the new one from now on is written over this.
            queue.submit([encoder.finish()]);
        }
        (self.buffer, self.size) = (new, size);
    }

    /// Room for `size` bytes, doubled until it is enough.
    pub(super) fn grow(&mut self, size: u64, keep: bool, label: &str, usage: BufferUsages, device: &RenderDevice, queue: &RenderQueue) {
        if size > self.size {
            self.resize(size.next_power_of_two().max(32 * 1024), keep, label, usage, device, queue);
        }
    }

    pub(super) fn get(&self) -> &Buffer {
        self.buffer.as_ref().expect("made before it is used")
    }
}

pub(super) fn part(buffer: &Buffer, offset: u64, size: u64) -> BufferBinding<'_> {
    BufferBinding { buffer, offset, size: NonZeroU64::new(size) }
}

pub(super) fn bytes_of(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// The stretch of a vertex buffer to bind for a mesh at `mesh` (bytes): all of it, so that
/// others share the binding, or what a binding may be at most, from a place it may start.
pub(super) fn stretch(size: u64, most: u64, apart: u64, mesh: std::ops::Range<u64>) -> std::ops::Range<u64> {
    if size <= most {
        return 0..size;
    }
    let from = mesh.start / apart * apart;
    from..(from + most / 4 * 4).min(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_buffer_too_large_to_bind_is_bound_round_the_mesh() {
        assert_eq!(stretch(1000, 1000, 256, 600..624), 0..1000);
        assert_eq!(stretch(4800, 1024, 256, 600..960), 512..1536);
        assert_eq!(stretch(4800, 1024, 256, 4776..4800), 4608..4800);
    }
}
