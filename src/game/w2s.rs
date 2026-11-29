//! World-to-screen math, ported from `WorldToClipSpaceConverter`,
//! `ClipSpaceCoordinates` and `NormalizedDeviceCoordinates`.

use super::{Matrix, Vec3};

/// Transforms a world position into clip space. `w <= 0` means the point is
/// behind the camera.
pub fn clip_space(matrix: &Matrix, position: Vec3) -> (f32, f32, f32, f32) {
    let x = matrix[0][0] * position.x
        + matrix[0][1] * position.y
        + matrix[0][2] * position.z
        + matrix[0][3];
    let y = matrix[1][0] * position.x
        + matrix[1][1] * position.y
        + matrix[1][2] * position.z
        + matrix[1][3];
    let z = matrix[2][0] * position.x
        + matrix[2][1] * position.y
        + matrix[2][2] * position.z
        + matrix[2][3];
    let w = matrix[3][0] * position.x
        + matrix[3][1] * position.y
        + matrix[3][2] * position.z
        + matrix[3][3];
    (x, y, z, w)
}

/// Projects `position` to pixel coordinates for a `width` x `height` viewport.
pub fn world_to_screen(
    matrix: &Matrix,
    position: Vec3,
    width: f32,
    height: f32,
) -> Option<(f32, f32)> {
    let (x, y, _z, w) = clip_space(matrix, position);
    if w < 0.001 {
        return None;
    }

    let inverse_w = 1.0 / w;
    let ndc_x = x * inverse_w;
    let ndc_y = y * inverse_w;

    Some(((ndc_x + 1.0) * 0.5 * width, (1.0 - ndc_y) * 0.5 * height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_projects_center() {
        let mut matrix = [[0.0f32; 4]; 4];
        for (index, row) in matrix.iter_mut().enumerate() {
            row[index] = 1.0;
        }

        let point = world_to_screen(
            &matrix,
            Vec3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            1920.0,
            1080.0,
        );
        assert_eq!(point, Some((960.0, 540.0)));
    }

    #[test]
    fn rejects_points_behind_camera() {
        let mut matrix = [[0.0f32; 4]; 4];
        for (index, row) in matrix.iter_mut().enumerate() {
            row[index] = 1.0;
        }
        // w = -1 puts the point behind the camera.
        matrix[3][2] = -1.0;
        let point = world_to_screen(
            &matrix,
            Vec3 {
                x: 0.0,
                y: 0.0,
                z: 1.0,
            },
            800.0,
            600.0,
        );
        assert_eq!(point, None);
    }

    #[test]
    fn ndc_corners_map_to_viewport() {
        let mut matrix = [[0.0f32; 4]; 4];
        matrix[0][0] = 1.0;
        matrix[1][1] = 1.0;
        matrix[3][3] = 1.0;

        let top_left = world_to_screen(
            &matrix,
            Vec3 {
                x: -1.0,
                y: 1.0,
                z: 0.0,
            },
            800.0,
            600.0,
        );
        assert_eq!(top_left, Some((0.0, 0.0)));

        let bottom_right = world_to_screen(
            &matrix,
            Vec3 {
                x: 1.0,
                y: -1.0,
                z: 0.0,
            },
            800.0,
            600.0,
        );
        assert_eq!(bottom_right, Some((800.0, 600.0)));
    }
}
