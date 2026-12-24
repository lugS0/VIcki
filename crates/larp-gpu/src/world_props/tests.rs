use super::*;
use crate::dlssfg::Camera;
use std::f32::consts::FRAC_PI_2;

fn view(inverted: bool) -> View {
    let camera = Camera {
        matrix: [
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [4096., 0., 0., 1.],
        ],
        near: 0.1,
        far: 1000.,
        fov_degrees: 90.,
        aspect: 1.,
    };
    assert!(View::validated(&camera, [1., 1000.], FRAC_PI_2, inverted).is_none());
    View::validated(&camera, [0.1, 1000.], FRAC_PI_2, inverted).unwrap()
}

fn mesh() -> Mesh<'static> {
    Mesh {
        vertices: &[
            Vertex {
                position: [1., 0., 0.],
                uv: [0., 0.],
            },
            Vertex {
                position: [0., 1., 0.],
                uv: [1., 0.],
            },
            Vertex {
                position: [0., 0., 0.],
                uv: [0., 1.],
            },
        ],
        indices: &[0, 1, 2],
        rgba: &[255, 255, 255, 255],
        width: 1,
        height: 1,
    }
}

#[test]
fn projection_tracks_actual_camera_and_depth_convention() {
    for reversed in [true, false] {
        let v = view(reversed);
        let p = |z| project(&v, [4096., 0., z], [200, 200]);
        assert_eq!(&p(-2.).unwrap()[..2], &[100., 100.]);
        assert_eq!(p(-2.).unwrap()[2] > p(-3.).unwrap()[2], reversed);
        assert!(p(1.).is_none());
        assert!(p(-0.01).is_none());
        assert!(p(-1001.).is_none());
        let mut slot = Slot::default();
        let now = Instant::now();
        let pos = [4096., 0., -2.];
        assert!(slot.submit(1, pos, 0., mesh(), now));
        let a = slot.fresh(now).unwrap().project(&v, [200, 200]).unwrap();
        assert_eq!(a.origin, [100, 50]);
        assert_eq!(a.vertices[0][0], 150.);
        assert!(slot.submit(1, pos, 90., mesh(), now));
        let b = slot.fresh(now).unwrap().project(&v, [200, 200]).unwrap();
        assert_eq!(b.vertices[0][1], 50.);
        assert_eq!(b.triangles.len(), 1);
        assert!(slot.submit(2, [4096., 3., -1.], 0., mesh(), now));
        assert!(slot.fresh(now).unwrap().project(&v, [200, 200]).is_none());
    }
}

#[test]
fn validation_ownership_and_expiry() {
    let mut slot = Slot::default();
    let now = Instant::now();
    let zero = [0.; 3];
    assert!(!slot.submit(0, zero, 0., mesh(), now));
    assert!(!slot.submit(1, zero, f32::NAN, mesh(), now));
    assert!(!slot.submit(
        1,
        zero,
        0.,
        Mesh {
            indices: &[0, 1, 3],
            ..mesh()
        },
        now
    ));
    assert!(!slot.submit(
        1,
        zero,
        0.,
        Mesh {
            width: 257,
            ..mesh()
        },
        now
    ));
    assert!(slot.submit(1, zero, 0., mesh(), now));
    let previous = slot.fresh(now).unwrap().mesh.clone();
    assert!(slot.submit(1, zero, 23., mesh(), now));
    assert!(Arc::ptr_eq(&slot.fresh(now).unwrap().mesh, &previous));
    assert!(slot.fresh(now + LIFE).is_none());
    assert_eq!(slot.0.as_ref().unwrap().stats.status, 6);
    assert!(slot.submit(2, zero, 0., mesh(), now + LIFE));
    assert!(!Arc::ptr_eq(
        &slot.fresh(now + LIFE).unwrap().mesh,
        &previous
    ));
}
