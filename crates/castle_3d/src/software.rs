//! CPU fallback for machines without a usable Metal device or shader compiler.
use super::{Model, Orbit};
use anyhow::{Result, ensure};
use euclid::default::{Vector2D, Vector3D};

type Vec3 = Vector3D<f32>;
type Vec2 = Vector2D<f32>;

impl Model {
    pub fn software_frame(&self, view: Orbit, width: u32, height: u32) -> Result<Vec<u8>> {
        ensure!(
            (1..=2048).contains(&width) && (1..=2048).contains(&height),
            "Invalid frame size"
        );
        let (center, radius) = self.bounds()?;
        let center = Vec3::from(center);
        let (sy, cy) = view.yaw.sin_cos();
        let (sp, cp) = view.pitch.sin_cos();
        let rotate = |v: Vec3| {
            let z = cy * v.z - sy * v.x;
            Vec3::new(cy * v.x + sy * v.z, cp * v.y - sp * z, sp * v.y + cp * z)
        };
        let scale = 1.5 * view.zoom * width.min(height) as f32;
        let size = Vec2::new(width as f32, height as f32);
        let light = Vec3::new(-0.5, 0.8, 0.65).normalize();
        let mut pixels = vec![0; (width * height * 4) as usize];
        let mut depth = vec![0.; (width * height) as usize];
        let mut budget = 100_000_000u64;
        for (range, material) in &self.parts {
            let texture = material.map(|i| &self.textures[i]);
            for face in self.indices[range.start as usize..range.end as usize]
                .as_chunks::<3>()
                .0
            {
                let vertices = [0, 1, 2].map(|i| self.vertices[face[i] as usize]);
                let positions =
                    vertices.map(|v| rotate((Vec3::from(v.position) - center) / radius));
                let [a, b, c] = positions;
                let face_normal = (b - a).cross(c - a);
                let inv = positions.map(|v| 1. / (3.5 - v.z));
                let [p, q, r] = [0, 1, 2].map(|i| {
                    let v = positions[i];
                    size * 0.5 + Vec2::new(v.x, -v.y) * (scale * inv[i])
                });
                let area = (q - p).cross(r - p);
                if area.abs() < 0.0001 {
                    continue;
                }
                let min = p.min(q).min(r).max(Vec2::zero()).min(size).floor();
                let max = p.max(q).max(r).min(size).max(Vec2::zero()).ceil();
                budget = budget
                    .checked_sub(((max.x - min.x) * (max.y - min.y)) as u64)
                    .ok_or_else(|| anyhow::anyhow!("Too complex for software preview"))?;
                let [na, nb, nc] = vertices.map(|v| rotate(v.normal.into()));
                let [ua, ub, uc] = vertices.map(|v| Vec2::from(v.uv));
                let color = vertices[0].color;
                for y in min.y as usize..max.y as usize {
                    for x in min.x as usize..max.x as usize {
                        let d = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - p;
                        let j = d.cross(r - p) / area;
                        let k = (q - p).cross(d) / area;
                        let i = 1. - j - k;
                        if i.min(j).min(k) < 0. {
                            continue;
                        }
                        let index = y * width as usize + x;
                        let z = i * inv[0] + j * inv[1] + k * inv[2];
                        if z <= depth[index] {
                            continue;
                        }
                        let [i, j, k] = [i * inv[0] / z, j * inv[1] / z, k * inv[2] / z];
                        let texel = if let Some(tex) = texture {
                            let uv = ua * i + ub * j + uc * k;
                            let coord =
                                |v: f32, n: u32| ((v.rem_euclid(1.) * n as f32) as u32).min(n - 1);
                            tex.get_pixel(coord(uv.x, tex.width()), coord(uv.y, tex.height()))
                                .0
                        } else {
                            [255; 4]
                        };
                        if color[3] * f32::from(texel[3]) < 127.5 {
                            continue;
                        }
                        depth[index] = z;
                        let normal = na * i + nb * j + nc * k;
                        let mut n = if normal.square_length() > 0.00001 {
                            normal
                        } else {
                            face_normal
                        }
                        .normalize();
                        if n.z < 0. {
                            n = -n;
                        }
                        let shade = 0.25 + 0.7 * n.dot(light).max(0.) + 0.1 * n.y;
                        let channel =
                            |ch: usize| (f32::from(texel[ch]) * (color[ch] * shade).sqrt()) as u8;
                        pixels[index * 4..index * 4 + 4].copy_from_slice(&[
                            channel(2),
                            channel(1),
                            channel(0),
                            255,
                        ]);
                    }
                }
            }
        }
        Ok(pixels)
    }
}
