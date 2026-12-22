//! How a line divides a shape, and what that scores. The page works out the same in
//! `frontend/frames/slice/cut.ts`, to show a cut before the server has kept it.

use std::ops::RangeInclusive;

/// A place in the square a shape sits in, 4000 across.
pub(crate) type Point = [i32; 2];
/// Two places a cut runs through, and on past.
pub(crate) type Line = [Point; 2];

/// How far off its square a line may be given from.
pub(crate) const REACH: RangeInclusive<i32> = -2000..=6000;
/// The least a cut takes off, in percent: any less and the line only grazed the shape.
const LEAST: f64 = 0.5;

/// Twice the area the corners enclose, less than zero when they run the other way around.
fn area(corners: &[[f64; 2]]) -> f64 {
    let next = corners.iter().cycle().skip(1);
    corners
        .iter()
        .zip(next)
        .map(|(p, q)| p[0] * q[1] - p[1] * q[0])
        .sum()
}

/// How much of the shape lies on one side of the line, in percent. Turning the line around
/// gives the other side's.
pub(super) fn side(shape: &[Point], [a, b]: Line) -> f64 {
    let (a, b) = (a.map(f64::from), b.map(f64::from));
    let corners: Vec<_> = shape.iter().map(|p| p.map(f64::from)).collect();
    let from = |p: &[f64; 2]| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    let mut kept = Vec::with_capacity(corners.len() + 2);
    for (p, q) in corners.iter().zip(corners.iter().cycle().skip(1)) {
        let (at, next) = (from(p), from(q));
        if at >= 0.0 {
            kept.push(*p);
        }
        if at * next < 0.0 {
            let t = at / (at - next);
            kept.push([p[0] + t * (q[0] - p[0]), p[1] + t * (q[1] - p[1])]);
        }
    }
    100.0 * area(&kept) / area(&corners)
}

/// What cutting along the line scores when `goal` percent was asked for, by the smaller piece:
/// 8 points off for each percent it is out. None when the line misses the shape.
pub(super) fn points(shape: &[Point], line: Line, goal: f64) -> Option<u8> {
    let side = side(shape, line);
    let smaller = side.min(100.0 - side);
    (smaller >= LEAST).then(|| (100.0 - 8.0 * (smaller - goal).abs()).round().max(0.0) as u8)
}
