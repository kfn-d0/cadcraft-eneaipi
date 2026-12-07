//! Lasso selection: the freehand path of a press-and-drag. Its points are kept in world
//! coordinates and judged on screen. Counterclockwise as seen selects as a crossing window does,
//! clockwise as a window does.

use cadcraft_geom::Vec2;
use egui::{Pos2, Shape, Stroke};

use super::Xf;
use super::draw::{dashed_polygon, selection_area_fill};
use crate::theme::Tokens;

/// Least distance (points) between two samples of the path.
const SPACING: f32 = 3.0;
/// Most samples kept: a longer path is thinned, keeping its shape.
const MAX_POINTS: usize = 1000;
/// How wide (points) a path must be to be a lasso. A straight drag encloses nothing, so it has no
/// direction: it stays a rectangular window.
const MIN_WIDTH: f32 = 4.0;

/// Add the pointer's position `p` to the path, unless it is too near the last sample.
pub(super) fn push(path: &mut Vec<Vec2>, p: Vec2, xf: &Xf) {
    if !p.is_finite() || path.last().is_some_and(|last| xf.to_screen(*last).distance(xf.to_screen(p)) < SPACING) {
        return;
    }
    if path.len() >= MAX_POINTS {
        let mut keep = false;
        path.retain(|_| {
            keep = !keep;
            keep
        });
    }
    path.push(p);
}

/// Whether the path is a lasso: three or more points, not all (nearly) on one line.
pub(super) fn is_lasso(path: &[Vec2], xf: &Xf) -> bool {
    let Some(origin) = path.first().map(|p| xf.to_screen(*p)) else { return false };
    let from_origin = |p: &Vec2| xf.to_screen(*p) - origin;
    let Some(axis) = path.iter().map(from_origin).max_by(|a, b| a.length_sq().total_cmp(&b.length_sq())) else { return false };
    let axis = axis.normalized();
    path.len() >= 3 && path.iter().map(from_origin).any(|d| (axis.x * d.y - axis.y * d.x).abs() > MIN_WIDTH)
}

/// Whether the lasso selects as a crossing window: its path runs counterclockwise on screen. Screen
/// Y points down, so that is a negative signed (shoelace) area there.
pub(super) fn is_crossing(path: &[Vec2], xf: &Xf) -> bool {
    let Some(origin) = path.first().map(|p| xf.to_screen(*p)) else { return false };
    let at = |p: &Vec2| xf.to_screen(*p) - origin;
    let twice_area: f64 = path
        .iter()
        .zip(path.iter().cycle().skip(1))
        .map(|(a, b)| {
            let (a, b) = (at(a), at(b));
            f64::from(a.x) * f64::from(b.y) - f64::from(b.x) * f64::from(a.y)
        })
        .sum();
    twice_area < 0.0
}

/// Draw the path being dragged: dashed while it is not yet a lasso, then with the fill and outline
/// of the window or crossing rectangle it selects like.
pub(super) fn draw(painter: &egui::Painter, xf: &Xf, path: &[Vec2], settings: &cadcraft_engine::Settings, t: &Tokens) {
    let lasso = is_lasso(path, xf);
    let crossing = lasso && is_crossing(path, xf);
    let mut pts: Vec<Pos2> = path.iter().map(|p| xf.to_screen(*p)).collect();
    if lasso && let Some(fill) = selection_area_fill(settings, crossing) {
        // A freehand outline is concave and may cross itself: fill it even-odd.
        let mut mesh = egui::Mesh::default();
        for triangle in cadcraft_render::triangulate_evenodd(&[path.to_vec()]).as_chunks::<3>().0 {
            let start = mesh.vertices.len() as u32;
            for p in triangle {
                mesh.colored_vertex(xf.to_screen(*p), fill);
            }
            mesh.add_triangle(start, start + 1, start + 2);
        }
        painter.add(Shape::mesh(mesh));
    }
    let stroke = Stroke::new(1.0, if crossing { t.crossing_stroke } else { t.window_stroke });
    if !lasso || crossing {
        painter.extend(dashed_polygon(painter.clip_rect(), &pts, stroke, 5.0, 3.0));
    } else {
        pts.extend(pts.first().copied());
        painter.add(Shape::line(pts, stroke));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Rect, pos2};

    fn path(points: &[(f64, f64)]) -> Vec<Vec2> {
        points.iter().map(|&(x, y)| Vec2::new(x, y)).collect()
    }

    fn view(twist: f64) -> Xf {
        Xf { rect: Rect::from_min_max(Pos2::ZERO, pos2(600.0, 400.0)), center: Vec2::ZERO, scale: 4.0, twist }
    }

    /// World Y is up, so a path counterclockwise in the drawing is counterclockwise as seen, in a
    /// turned view too.
    #[test]
    fn a_counterclockwise_path_is_crossing_and_a_clockwise_one_is_not() {
        let mut square = path(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]);
        for twist in [0.0, 2.0] {
            assert!(is_crossing(&square, &view(twist)), "twist {twist}");
        }
        square.reverse();
        for twist in [0.0, 2.0] {
            assert!(!is_crossing(&square, &view(twist)), "twist {twist}");
        }
    }

    #[test]
    fn a_straight_drag_is_no_lasso_even_there_and_back() {
        let xf = view(0.0);
        assert!(!is_lasso(&path(&[(0.0, 0.0), (5.0, 5.0), (20.0, 20.0), (2.0, 2.0)]), &xf));
        assert!(!is_lasso(&path(&[(0.0, 0.0), (20.0, 0.0)]), &xf));
        assert!(is_lasso(&path(&[(0.0, 0.0), (20.0, 0.0), (20.0, 20.0)]), &xf));
    }

    #[test]
    fn a_very_long_path_stays_bounded_and_keeps_its_ends() {
        let xf = view(0.0);
        let mut got = Vec::new();
        for i in 0..5 * MAX_POINTS {
            push(&mut got, Vec2::new(i as f64, 0.0), &xf);
        }
        assert!(got.len() <= MAX_POINTS);
        assert_eq!(got.first(), Some(&Vec2::new(0.0, 0.0)));
        assert_eq!(got.last(), Some(&Vec2::new((5 * MAX_POINTS - 1) as f64, 0.0)));
    }
}
