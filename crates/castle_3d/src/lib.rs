//! Static triangle scenes and an offscreen viewer, independent of Castle and GPUI.
mod glb;
mod render;
mod software;

use anyhow::{Context, Result, ensure};
use euclid::default::Point3D;
pub use render::{Renderer, Scene};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
}

impl Default for Orbit {
    fn default() -> Self {
        Self {
            yaw: -0.45,
            pitch: 0.28,
            zoom: 1.,
        }
    }
}

impl Orbit {
    pub fn adjusted(self, dx: f32, dy: f32, scale: f32) -> Self {
        Self {
            yaw: (self.yaw + dx).rem_euclid(std::f32::consts::TAU),
            pitch: (self.pitch + dy).clamp(-1.57, 1.57),
            zoom: (self.zoom * scale).clamp(0.2, 8.),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    color: [f32; 4],
}

#[derive(Default)]
pub struct Model {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
    parts: Vec<(std::ops::Range<u32>, Option<usize>)>,
    textures: Vec<image::RgbaImage>,
}

const MAX_VERTICES: usize = 1_500_000;
const MAX_INDICES: usize = 6_000_000;

impl Model {
    pub fn decode(extension: &str, bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() <= 50 * 1024 * 1024, "Model exceeds 50 MiB");
        let model = match extension.to_ascii_lowercase().as_str() {
            "glb" => glb::decode(bytes)?,
            "obj" => obj(std::str::from_utf8(bytes)?)?,
            _ => anyhow::bail!("Expected GLB or OBJ"),
        };
        ensure!(!model.indices.is_empty(), "No triangle geometry");
        Ok(model)
    }

    fn bounds(&self) -> Result<([f32; 3], f32)> {
        let mut min = Point3D::splat(f32::MAX);
        let mut max = Point3D::splat(f32::MIN);
        for &i in &self.indices {
            let p = Point3D::from(self.vertices[i as usize].position);
            min = min.min(p);
            max = max.max(p);
        }
        let center = min.lerp(max, 0.5);
        let radius = self
            .indices
            .iter()
            .map(|&i| center.distance_to(self.vertices[i as usize].position.into()))
            .fold(0., f32::max);
        ensure!(radius.is_finite() && radius > 0., "Invalid model size");
        Ok((center.to_array(), radius))
    }
}

// Geometry-only OBJ. Never follow mtllib paths from imported files.
fn obj(text: &str) -> Result<Model> {
    let mut model = Model::default();
    for line in text.lines() {
        let mut fields = line
            .split('#')
            .next()
            .unwrap_or_default()
            .split_ascii_whitespace();
        match fields.next() {
            Some("v") => {
                ensure!(model.vertices.len() < MAX_VERTICES, "Too many vertices");
                let mut position = [0f32; 3];
                for v in &mut position {
                    *v = fields.next().context("Incomplete vertex")?.parse()?;
                    ensure!(v.is_finite(), "Invalid vertex");
                }
                model.vertices.push(Vertex {
                    position,
                    normal: [0.; 3],
                    uv: [0.; 2],
                    color: [0.76, 0.8, 0.86, 1.],
                });
            }
            Some("f") => {
                let mut face = fields.map(|field| -> Result<u32> {
                    let i: i64 = field.split('/').next().unwrap_or_default().parse()?;
                    let n = model.vertices.len() as i64;
                    let index = if i < 0 { n + i } else { i - 1 };
                    ensure!((0..n).contains(&index), "Invalid face index");
                    Ok(index as u32)
                });
                let a = face.next().context("Incomplete face")??;
                let mut b = face.next().context("Incomplete face")??;
                let start = model.indices.len();
                for c in face {
                    let c = c?;
                    ensure!(model.indices.len() < MAX_INDICES, "Too many triangles");
                    model.indices.extend([a, b, c]);
                    b = c;
                }
                ensure!(model.indices.len() > start, "Incomplete face");
            }
            _ => {}
        }
    }
    model.parts.push((0..model.indices.len() as u32, None));
    Ok(model)
}

#[cfg(test)]
mod tests {
    use super::*;
    const QUAD: &[u8] = b"v -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nf -4 -3 -2 -1";

    #[test]
    fn triangulates_obj_and_rejects_bad_indices() {
        assert_eq!(
            Model::decode("OBJ", QUAD).unwrap().indices,
            [0, 1, 2, 0, 2, 3]
        );
        assert!(Model::decode("obj", b"v 0 0 0\nf 1 2 3").is_err());
    }

    #[test]
    #[ignore = "requires a Metal device"]
    fn renders_and_rotates_on_metal() {
        let renderer = Renderer::new().unwrap();
        let scene = renderer
            .upload(Model::decode("obj", QUAD).unwrap())
            .unwrap();
        let view = Orbit::default();
        let frame = renderer.frame(&scene, view, 233, 192).unwrap();
        assert_eq!(frame.len(), 233 * 192 * 4);
        assert!(
            frame
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[3] != 0)
                .count()
                > 3000
        );
        assert_ne!(
            frame,
            renderer
                .frame(&scene, view.adjusted(1.7, 0., 1.), 233, 192)
                .unwrap()
        );
    }
}
