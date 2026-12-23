struct Camera {
    center_radius: vec4f,
    angles_scale: vec4f,
}
@group(0) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(0) var albedo: texture_2d<f32>;
@group(1) @binding(1) var filtering: sampler;

struct Vertex {
    @builtin(position) clip: vec4f,
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) color: vec4f,
}

fn rotate(v: vec3f) -> vec3f {
    let c = cos(camera.angles_scale.xy);
    let s = sin(camera.angles_scale.xy);
    let z = v.z*c.x - v.x*s.x;
    return vec3f(v.x*c.x + v.z*s.x, v.y*c.y - z*s.y, v.y*s.y + z*c.y);
}

@vertex fn vertex(@location(0) p: vec3f, @location(1) n: vec3f,
                  @location(2) uv: vec2f, @location(3) color: vec4f) -> Vertex {
    let v = rotate((p - camera.center_radius.xyz) / camera.center_radius.w);
    let w = 3.5 - v.z;
    let clip = vec4f(v.xy * camera.angles_scale.zw * 3.0, w - 2.0, w);
    return Vertex(clip, v, rotate(n), uv, color);
}

@fragment fn fragment(in: Vertex) -> @location(0) vec4f {
    let face = cross(dpdy(in.position), dpdx(in.position));
    var n = normalize(select(face, in.normal, dot(in.normal,in.normal) > 0.00001));
    let eye = normalize(vec3f(0,0,3.5) - in.position);
    n = select(n, -n, dot(n,eye) < 0.);
    let light = normalize(vec3f(-0.5, 0.8, 0.65));
    let diffuse = 0.25 + 0.7 * max(0., dot(light,n)) + 0.1 * n.y;
    let specular = 0.13 * pow(max(0.,dot(normalize(light+eye), n)), 36.);
    let base = textureSample(albedo,filtering,in.uv) * in.color;
    if base.a < 0.5 { discard; }
    return vec4f(base.rgb * diffuse + vec3f(specular), 1.);
}
