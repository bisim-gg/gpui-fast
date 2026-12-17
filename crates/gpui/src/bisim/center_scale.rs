//! A centered paint transform for temporary surfaces. Run while compiling
//! the display list so glyphs reuse the same atlas entries on every frame.
//! Original operations stay at rest for retained views and scroll replay.

use std::ops::Range;
use std::rc::Rc;

use crate::fast::rounded_clip::Shape;
use crate::{Bounds, Pixels, Primitive, ScaledPixels, TransformationMatrix, Window, point, size};

impl Window {
    /// Paint a surface about its final center at a fraction of its size.
    /// Layout, hit targets and the backdrop stay at rest. Call inside the
    /// deferred draw, on the panel itself. Nested scopes share the outer zoom.
    pub fn with_center_scale<R>(
        &mut self,
        bounds: Bounds<Pixels>,
        factor: f32,
        paint: impl FnOnce(&mut Self) -> R,
    ) -> R {
        if !(factor > 0. && factor < 1.) || bounds.is_empty() {
            return paint(self);
        }
        let center = bounds.center().scale(self.scale_factor());
        let scene = &mut self.next_frame.scene;
        if scene
            .fast_rounded_clip
            .zooms
            .last()
            .is_some_and(|zoom| zoom.range.end == usize::MAX)
        {
            return paint(self);
        }
        let start = scene.len();
        scene.fast_rounded_clip.zooms.push(Zoom {
            range: start..usize::MAX,
            scale: Scale {
                factor,
                offset: center.map(|v| v * (1. - factor)),
            },
        });
        let result = paint(self);
        let scene = &mut self.next_frame.scene;
        let end = scene.len();
        if start == end {
            scene.fast_rounded_clip.zooms.pop();
        } else {
            scene.fast_rounded_clip.zooms.last_mut().unwrap().range.end = end;
        }
        result
    }
}

pub(crate) struct Zoom {
    range: Range<usize>,
    scale: Scale,
}

#[derive(Clone, Copy)]
pub(crate) struct Scale {
    factor: f32,
    offset: crate::Point<ScaledPixels>,
}

impl Zoom {
    /// The compiler visits operations in order. Skip each completed
    /// interval once, even when several menus are painted in one frame.
    pub(crate) fn at(remaining: &mut &[Zoom], index: usize) -> Option<Scale> {
        while let Some((first, rest)) = remaining.split_first() {
            if index < first.range.end {
                return (index >= first.range.start).then_some(first.scale);
            }
            *remaining = rest;
        }
        None
    }
}

impl Scale {
    fn bounds(self, b: &mut Bounds<ScaledPixels>) {
        b.origin = b.origin.map(|v| v * self.factor) + self.offset;
        b.size = b.size.map(|v| v * self.factor);
    }

    pub(crate) fn shape(self, mut shape: Shape) -> Shape {
        self.bounds(&mut shape.bounds);
        shape.radii = shape.radii.map(|radius| radius.map(|v| v * self.factor));
        shape
    }

    fn sprite(self, transform: &mut TransformationMatrix) {
        *transform = TransformationMatrix::unit()
            .translate(self.offset)
            .scale(size(self.factor, self.factor))
            .compose(*transform);
    }

    pub(crate) fn apply(self, p: &mut Primitive) {
        let length = |v: &ScaledPixels| *v * self.factor;
        match p {
            Primitive::Shadow(v) => {
                self.bounds(&mut v.bounds);
                self.bounds(&mut v.shape_bounds);
                self.bounds(&mut v.content_mask.bounds);
                v.blur_radius *= self.factor;
                v.corner_radii = v.corner_radii.map(length);
                v.shape_corner_radii = v.shape_corner_radii.map(length);
            }
            Primitive::Quad(v) => {
                self.bounds(&mut v.bounds);
                self.bounds(&mut v.content_mask.bounds);
                v.corner_radii = v.corner_radii.map(length);
                v.border_widths = v.border_widths.map(length);
            }
            Primitive::Path(v) => {
                self.bounds(&mut v.bounds);
                self.bounds(&mut v.paint.bounds);
                self.bounds(&mut v.paint.content_mask.bounds);
                v.tiles = Rc::new(
                    v.tiles
                        .transformed(self.factor, point(self.offset.x.0, self.offset.y.0)),
                );
            }
            Primitive::Underline(v) => {
                self.bounds(&mut v.bounds);
                self.bounds(&mut v.content_mask.bounds);
                v.thickness *= self.factor;
            }
            Primitive::MonochromeSprite(v) => {
                self.sprite(&mut v.transformation);
                self.bounds(&mut v.content_mask.bounds);
            }
            Primitive::SubpixelSprite(v) => {
                self.sprite(&mut v.transformation);
                self.bounds(&mut v.content_mask.bounds);
            }
            Primitive::PolychromeSprite(v) => {
                self.bounds(&mut v.bounds);
                self.bounds(&mut v.content_mask.bounds);
                v.corner_radii = v.corner_radii.map(length);
            }
            Primitive::Surface(v) => {
                self.bounds(&mut v.bounds);
                self.bounds(&mut v.content_mask.bounds);
            }
            // A native view has its own platform window and input coordinates.
            Primitive::NativeView(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Scale, Zoom};
    use crate::fast::rounded_clip::{self, ClipOperation, Shape};
    use crate::{
        Bounds, ContentMask, Corners, Primitive, Quad, ScaledPixels, Scene, TransformationMatrix,
        point, scene::PaintOperation, size,
    };

    fn quad(x: f32) -> Quad {
        let bounds = Bounds::new(
            point(ScaledPixels(x), ScaledPixels(20.)),
            size(ScaledPixels(80.), ScaledPixels(40.)),
        );
        Quad {
            bounds,
            content_mask: ContentMask { bounds },
            ..Default::default()
        }
    }

    #[test]
    fn centered_scale_keeps_backdrop_siblings_and_replay_at_rest() {
        let mut scene = Scene::default();
        for x in [0., 100., 200.] {
            scene.insert_primitive(quad(x));
        }
        let center = quad(100.).bounds.center();
        scene.fast_rounded_clip.zooms.push(Zoom {
            range: 1..2,
            scale: Scale {
                factor: 0.5,
                offset: center.map(|v| v * 0.5),
            },
        });
        scene.finish();
        scene.quads.sort_by_key(|q| q.bounds.left());
        assert_eq!(scene.quads[0].bounds, quad(0.).bounds);
        assert_eq!(scene.quads[1].bounds.center(), center);
        assert_eq!(scene.quads[1].bounds.size.width, ScaledPixels(40.));
        assert_eq!(scene.quads[1].content_mask.bounds, scene.quads[1].bounds);
        assert_eq!(scene.quads[2].bounds, quad(200.).bounds);
        let PaintOperation::Primitive(Primitive::Quad(q)) = &scene.paint_operations[1] else {
            panic!()
        };
        assert_eq!(q.bounds, quad(100.).bounds);
        let mut replay = Scene::default();
        replay.replay(0..scene.len(), &scene);
        replay.finish();
        assert!(
            replay
                .quads
                .iter()
                .all(|q| q.bounds.size.width == ScaledPixels(80.))
        );
        scene.clear();
        assert!(scene.fast_rounded_clip.zooms.is_empty());
    }

    #[test]
    fn rounded_clip_zooms_with_the_child() {
        let mut scene = Scene::default();
        let bounds = quad(100.).bounds;
        let radius = size(ScaledPixels(6.), ScaledPixels(8.));
        let shape = Shape {
            bounds,
            radii: Corners::all(ScaledPixels(6.)).map(|_| radius),
        };
        rounded_clip::record(&mut scene, ClipOperation::Begin(shape));
        scene.insert_primitive(quad(100.));
        rounded_clip::record(&mut scene, ClipOperation::End);
        scene.fast_rounded_clip.zooms.push(Zoom {
            range: 0..3,
            scale: Scale {
                factor: 0.5,
                offset: bounds.center().map(|v| v * 0.5),
            },
        });
        scene.finish();
        let clip = &scene.polychrome_sprites[0];
        assert_eq!(clip.bounds.center(), bounds.center());
        assert_eq!(clip.bounds.size.height, ScaledPixels(20.));
        assert_eq!(clip.corner_radii.top_left, ScaledPixels(3.));
        assert_eq!(scene.fast_rounded_clip.scopes[0].shape, shape);
    }

    #[test]
    fn sprites_keep_their_own_transform_and_the_center_does_not_move() {
        let scale = Scale {
            factor: 0.5,
            offset: point(ScaledPixels(70.), ScaledPixels(20.)),
        };
        let mut sprite =
            TransformationMatrix::unit().translate(point(ScaledPixels(100.), ScaledPixels(0.)));
        scale.sprite(&mut sprite);
        let moved = sprite.transform_bounds(quad(0.).bounds);
        assert_eq!(moved.center(), quad(100.).bounds.center());
        assert_eq!(moved.size.width, ScaledPixels(40.));
    }
}
