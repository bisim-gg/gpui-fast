//! A picture's edge sampled from the picture alone (`directx_atlas`).
//!
//! The atlas packs tiles side by side, and a picture is sampled with linear
//! filtering. Drawn larger than its pixels, or at a position that is not a
//! whole pixel, the column of pixels at its edge samples within half a texel
//! of its tile's edge, and so takes part of the texel beyond it: the
//! neighbouring tile's (another picture, a mask), or, for a tile at the
//! atlas's edge, the texel at the opposite edge (the sampler wraps). A
//! picture whose edge is clear then shows a faint 1 px line of whatever lies
//! next to it (most likely the line Add Emoji's stage once showed in the
//! Persian interface, down the dim at the picture's clear side), and an
//! opaque edge fades. A browser samples a picture clamped to its own edge.
//!
//! Each picture's tile (`AtlasTextureKind::Polychrome`) is allocated with a
//! 1 px gutter round it, filled with a copy of the picture's edge pixels
//! (its corners with its corners'), and the tile's bounds are the picture's
//! inside it: sampling past the edge reads the edge again, as a clamp does.
//! Colour emoji glyphs are polychrome tiles too and get the gutter; the
//! other glyphs (monochrome and subpixel tiles), drawn on whole pixels at
//! their own size, keep upstream's packing.

use gpui::{AtlasTextureKind, AtlasTile, Bounds, DevicePixels, Size, point, size};

/// The tiles' largest side (`directx_atlas`'s `MAX_ATLAS_SIZE`).
const MAX: i32 = 16384;

/// The gutter round a tile of `kind` and `inner` size: 1 for a picture that
/// fits in the largest atlas with it, else 0.
pub(crate) fn width(kind: AtlasTextureKind, inner: Size<DevicePixels>) -> i32 {
    let fits = inner.width.0 + 2 <= MAX && inner.height.0 + 2 <= MAX;
    (kind == AtlasTextureKind::Polychrome && fits && inner.width.0 > 0 && inner.height.0 > 0) as i32
}

/// The size to allocate for a tile of `kind` and `inner` size, its gutter
/// round it.
pub(crate) fn outer(kind: AtlasTextureKind, inner: Size<DevicePixels>) -> Size<DevicePixels> {
    grown(inner, width(kind, inner))
}

fn grown(inner: Size<DevicePixels>, gutter: i32) -> Size<DevicePixels> {
    size(
        DevicePixels(inner.width.0 + 2 * gutter),
        DevicePixels(inner.height.0 + 2 * gutter),
    )
}

/// `tile`, allocated at [`outer`]'s size with its bounds at the
/// allocation's corner and of the inner size, with its bounds moved inside
/// its gutter.
pub(crate) fn inset(mut tile: AtlasTile) -> AtlasTile {
    let gutter = width(tile.texture_id.kind, tile.bounds.size);
    let origin = tile.bounds.origin;
    tile.bounds.origin = point(
        DevicePixels(origin.x.0 + gutter),
        DevicePixels(origin.y.0 + gutter),
    );
    tile
}

/// The bounds and pixels to upload for a tile of `kind` at `inner` bounds
/// holding `bytes` (`bytes_per_pixel` each): the tile with its gutter, its
/// edge pixels copied into it; `None` for a tile without a gutter.
pub(crate) fn padded(
    kind: AtlasTextureKind,
    inner: Bounds<DevicePixels>,
    bytes: &[u8],
    bytes_per_pixel: usize,
) -> Option<(Bounds<DevicePixels>, Vec<u8>)> {
    let gutter = width(kind, inner.size);
    if gutter == 0 {
        return None;
    }
    let (w, h) = (inner.size.width.0 as usize, inner.size.height.0 as usize);
    if bytes.len() < w * h * bytes_per_pixel {
        return None;
    }
    Some((
        Bounds {
            origin: point(
                inner.origin.x - DevicePixels(1),
                inner.origin.y - DevicePixels(1),
            ),
            size: grown(inner.size, 1),
        },
        extend(bytes, w, h, bytes_per_pixel),
    ))
}

/// `bytes`, `w` by `h` pixels, with a 1 px border round it that repeats its
/// edge.
fn extend(bytes: &[u8], w: usize, h: usize, bpp: usize) -> Vec<u8> {
    let row = w * bpp;
    let out_row = (w + 2) * bpp;
    let mut out = Vec::with_capacity(out_row * (h + 2));
    for y in 0..h + 2 {
        let source = &bytes[y.saturating_sub(1).min(h - 1) * row..][..row];
        out.extend_from_slice(&source[..bpp]);
        out.extend_from_slice(source);
        out.extend_from_slice(&source[row - bpp..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{MAX, extend, padded, width};
    use gpui::{AtlasTextureKind, Bounds, DevicePixels, point, size};

    #[test]
    fn the_border_repeats_the_edge() {
        // 2 by 2 pixels of one byte: 1 2 / 3 4.
        let out = extend(&[1, 2, 3, 4], 2, 2, 1);
        assert_eq!(
            out,
            [
                1, 1, 2, 2, //
                1, 1, 2, 2, //
                3, 3, 4, 4, //
                3, 3, 4, 4,
            ]
        );
        // Four bytes a pixel: whole pixels are repeated.
        let out = extend(&[1, 2, 3, 4], 1, 1, 4);
        assert_eq!(out, [1, 2, 3, 4].repeat(9));
    }

    #[test]
    fn only_pictures_get_a_gutter() {
        let s = size(DevicePixels(10), DevicePixels(20));
        assert_eq!(width(AtlasTextureKind::Polychrome, s), 1);
        assert_eq!(width(AtlasTextureKind::Monochrome, s), 0);
        assert_eq!(width(AtlasTextureKind::Subpixel, s), 0);
        assert_eq!(
            width(
                AtlasTextureKind::Polychrome,
                size(DevicePixels(MAX), DevicePixels(4))
            ),
            0
        );
        let bounds = Bounds {
            origin: point(DevicePixels(5), DevicePixels(7)),
            size: s,
        };
        let (outer_bounds, bytes) = padded(
            AtlasTextureKind::Polychrome,
            bounds,
            &vec![9; 10 * 20 * 4],
            4,
        )
        .unwrap();
        assert_eq!(outer_bounds.origin, point(DevicePixels(4), DevicePixels(6)));
        assert_eq!(outer_bounds.size, size(DevicePixels(12), DevicePixels(22)));
        assert_eq!(bytes.len(), 12 * 22 * 4);
        assert!(padded(AtlasTextureKind::Monochrome, bounds, &[0; 200], 1).is_none());
    }
}
