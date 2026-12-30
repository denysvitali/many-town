//! Draws one model with WebGL 2, in the colours it was given: sun, sky, and a
//! shadow on the ground.
use crate::orbit::{Orbit, Vec3};
use map_package::glb::Shape;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{HtmlCanvasElement, WebGl2RenderingContext as Gl, WebGlBuffer, WebGlProgram, WebGlUniformLocation};

const SUN: Vec3 = [0.55, 0.72, 0.42];
/// Floats for each corner: place, normal, colour, and how much it mirrors.
const CORNER: usize = 10;

const VERTEX: &str = "#version 300 es
layout(location=0) in vec3 at; layout(location=1) in vec3 normal; layout(location=2) in vec4 paint;
uniform mat4 view; uniform vec3 sun; uniform int part;
out vec3 p; out vec3 n; out vec4 c;
void main() {
  p = at; n = normal; c = paint;
  // The shadow is the model itself, pressed onto the ground along the light.
  if (part == 1) { p.y = max(p.y, 0.0); p -= sun * (p.y / sun.y); }
  gl_Position = view * vec4(p, 1.0);
}";
const FRAGMENT: &str = "#version 300 es
precision highp float; precision highp int;
in vec3 p; in vec3 n; in vec4 c;
uniform vec3 eye, sun; uniform vec4 round_; uniform int part;
out vec4 color;
vec3 shown(vec3 v) { v = v / (1.0 + 0.18 * v); return mix(12.92 * v, 1.055 * pow(v, vec3(1.0 / 2.4)) - 0.055, step(0.0031308, v)); }
void main() {
  float fade = 1.0 - smoothstep(0.55, 1.0, length(p.xz - round_.xz) / round_.w);
  if (part == 1) { color = vec4(0.05, 0.08, 0.12, 0.34 * fade); return; }
  if (part == 2) { color = vec4(shown(vec3(0.52, 0.55, 0.47)), fade); return; }
  vec3 to = normalize(eye - p), m = normalize(n);
  if (dot(m, to) < 0.0) m = -m;
  float up = 0.5 + 0.5 * m.y;
  vec3 light = mix(vec3(0.20, 0.19, 0.17), vec3(0.40, 0.46, 0.55), up) + vec3(1.02, 0.95, 0.84) * max(dot(m, sun), 0.0);
  vec3 lit = c.rgb * light;
  vec3 back = reflect(-to, m);
  vec3 sky = mix(vec3(0.55, 0.62, 0.68), vec3(0.24, 0.42, 0.72), clamp(back.y * 1.4, 0.0, 1.0));
  sky += vec3(1.4) * pow(max(dot(back, sun), 0.0), 220.0);
  float edge = pow(1.0 - max(dot(m, to), 0.0), 5.0);
  lit = mix(lit, sky, c.a * (0.22 + 0.78 * edge));
  color = vec4(shown(lit), 1.0);
}";

pub struct Stage {
    gl: Gl,
    buffer: WebGlBuffer,
    corners: i32,
    view: Option<WebGlUniformLocation>,
    eye: Option<WebGlUniformLocation>,
    round: Option<WebGlUniformLocation>,
    part: Option<WebGlUniformLocation>,
}

impl Stage {
    pub fn new(canvas: &HtmlCanvasElement) -> Result<Self, JsValue> {
        let options = js_sys::Object::new();
        for (key, on) in [("antialias", true), ("stencil", true), ("alpha", true)] {
            js_sys::Reflect::set(&options, &key.into(), &on.into())?;
        }
        let gl: Gl = canvas.get_context_with_context_options("webgl2", &options)?.ok_or("no WebGL 2")?.dyn_into()?;
        let program = program(&gl)?;
        gl.use_program(Some(&program));
        let buffer = gl.create_buffer().ok_or("no buffer")?;
        gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&buffer));
        for (i, (size, offset)) in [(3, 0), (3, 3), (4, 6)].into_iter().enumerate() {
            gl.enable_vertex_attrib_array(i as u32);
            gl.vertex_attrib_pointer_with_i32(i as u32, size, Gl::FLOAT, false, CORNER as i32 * 4, offset * 4);
        }
        let find = |name| gl.get_uniform_location(&program, name);
        let [x, y, z] = sun();
        gl.uniform3f(find("sun").as_ref(), x, y, z);
        gl.enable(Gl::DEPTH_TEST);
        gl.blend_func_separate(Gl::SRC_ALPHA, Gl::ONE_MINUS_SRC_ALPHA, Gl::ONE, Gl::ONE_MINUS_SRC_ALPHA);
        let (view, eye, round, part) = (find("view"), find("eye"), find("round_"), find("part"));
        Ok(Self { buffer, corners: 0, view, eye, round, part, gl })
    }

    /// Takes a model, or with `None` forgets the last one.
    pub fn load(&mut self, shape: Option<&Shape>) -> Option<Orbit> {
        let (mut corners, mut low, mut high) = (Vec::new(), [f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        if let Some(shape) = shape {
            corners.reserve(shape.triangles.len() * 3 * CORNER);
            for (triangle, paint) in shape.triangles.iter().zip(&shape.paints) {
                let [a, b, c] = triangle.map(|p| p.map(|v| v as f32));
                let normal = unit(cross(minus(b, a), minus(c, a)));
                let name = shape.material_names.get(paint.material).map_or("", String::as_str);
                let mirror = if name.starts_with("glass") { 1.0 } else { 0.0 };
                for p in [a, b, c] {
                    corners.extend(p.iter().chain(&normal).chain(&paint.color).chain([&mirror]));
                    for i in 0..3 {
                        (low[i], high[i]) = (low[i].min(p[i]), high[i].max(p[i]));
                    }
                }
            }
        }
        self.corners = (corners.len() / CORNER) as i32;
        // The ground, two triangles that reach far enough for any shadow.
        low[1] = low[1].max(0.0);
        let found = (self.corners > 0).then(|| Orbit::new(low, high));
        if let Some(o) = &found {
            let far = o.radius * GROUND;
            for [x, z] in [[-1.0, -1.0], [-1.0, 1.0], [1.0, 1.0], [-1.0, -1.0], [1.0, 1.0], [1.0, -1.0]] {
                corners.extend([o.middle[0] + x * far, 0.0, o.middle[2] + z * far]);
                corners.extend([0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
            }
        }
        self.gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&self.buffer));
        // SAFETY: a view of memory that nothing grows before it is copied.
        let bytes = unsafe { js_sys::Float32Array::view(&corners) };
        self.gl.buffer_data_with_array_buffer_view(Gl::ARRAY_BUFFER, &bytes, Gl::STATIC_DRAW);
        found
    }

    pub fn draw(&self, orbit: &Orbit, [width, height]: [u32; 2]) {
        let (gl, aspect) = (&self.gl, width as f32 / height as f32);
        gl.viewport(0, 0, width as i32, height as i32);
        gl.clear_color(0.0, 0.0, 0.0, 0.0);
        gl.clear(Gl::COLOR_BUFFER_BIT | Gl::DEPTH_BUFFER_BIT | Gl::STENCIL_BUFFER_BIT);
        gl.uniform_matrix4fv_with_f32_array(self.view.as_ref(), false, &orbit.matrix(aspect));
        let [x, y, z] = orbit.eye(aspect);
        gl.uniform3f(self.eye.as_ref(), x, y, z);
        let [x, y, z] = orbit.middle;
        gl.uniform4f(self.round.as_ref(), x, y, z, orbit.radius * GROUND);
        // The model hides the ground, then the shadow falls where nothing stands, once in each place.
        let part = |n| gl.uniform1i(self.part.as_ref(), n);
        part(0);
        gl.draw_arrays(Gl::TRIANGLES, 0, self.corners);
        gl.enable(Gl::BLEND);
        gl.depth_mask(false);
        part(2);
        gl.draw_arrays(Gl::TRIANGLES, self.corners, 6);
        gl.enable(Gl::STENCIL_TEST);
        gl.stencil_func(Gl::EQUAL, 0, 0xff);
        gl.stencil_op(Gl::KEEP, Gl::KEEP, Gl::INCR);
        part(1);
        gl.draw_arrays(Gl::TRIANGLES, 0, self.corners);
        gl.disable(Gl::STENCIL_TEST);
        gl.depth_mask(true);
        gl.disable(Gl::BLEND);
    }
}

/// The ground, in radii of the object.
const GROUND: f32 = 2.6;

fn sun() -> Vec3 {
    unit(SUN)
}

fn minus(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(v: Vec3) -> Vec3 {
    let length = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-12);
    v.map(|x| x / length)
}

fn program(gl: &Gl) -> Result<WebGlProgram, JsValue> {
    let program = gl.create_program().ok_or("no program")?;
    for (kind, text) in [(Gl::VERTEX_SHADER, VERTEX), (Gl::FRAGMENT_SHADER, FRAGMENT)] {
        let shader = gl.create_shader(kind).ok_or("no shader")?;
        gl.shader_source(&shader, text);
        gl.compile_shader(&shader);
        if !gl.get_shader_parameter(&shader, Gl::COMPILE_STATUS).is_truthy() {
            return Err(gl.get_shader_info_log(&shader).unwrap_or_default().into());
        }
        gl.attach_shader(&program, &shader);
    }
    gl.link_program(&program);
    if !gl.get_program_parameter(&program, Gl::LINK_STATUS).is_truthy() {
        return Err(gl.get_program_info_log(&program).unwrap_or_default().into());
    }
    Ok(program)
}
