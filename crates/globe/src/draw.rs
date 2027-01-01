use crate::View;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{HtmlCanvasElement, HtmlImageElement, WebGl2RenderingContext as Gl, WebGlUniformLocation};

const VERTEX: &str = "#version 300 es
void main(){
    vec2 xy=vec2((gl_VertexID<<1)&2,gl_VertexID&2);
    gl_Position=vec4(2.*xy-1.,0.,1.);
}";

pub struct Globe {
    pub canvas: HtmlCanvasElement,
    pub gl: Gl,
    slots: Option<WebGlUniformLocation>,
    tiles: Option<WebGlUniformLocation>,
    hidden: Option<WebGlUniformLocation>,
    blend: Option<WebGlUniformLocation>,
    viewport: Option<WebGlUniformLocation>,
    center: Option<WebGlUniformLocation>,
}

impl Globe {
    pub fn new(canvas: HtmlCanvasElement, image: &HtmlImageElement) -> Result<Self, JsValue> {
        let gl: Gl = canvas.get_context("webgl2")?.ok_or("No WebGL 2")?.dyn_into()?;
        let program = gl.create_program().ok_or("No program")?;
        for (kind, source) in [(Gl::VERTEX_SHADER, VERTEX), (Gl::FRAGMENT_SHADER, include_str!("earth.frag"))] {
            let shader = gl.create_shader(kind).ok_or("No shader")?;
            gl.shader_source(&shader, source);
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
        gl.use_program(Some(&program));
        let center = gl.get_uniform_location(&program, "center");
        let viewport = gl.get_uniform_location(&program, "viewport");
        gl.uniform1i(gl.get_uniform_location(&program, "atlas").as_ref(), 1);
        let slots = gl.get_uniform_location(&program, "slots[0]");
        let tiles = gl.get_uniform_location(&program, "tiles[0]");
        let hidden = gl.get_uniform_location(&program, "hiddenShare");
        let blend = gl.get_uniform_location(&program, "blend");
        let globe = Self { canvas, gl, viewport, center, slots, tiles, blend, hidden };
        globe.texture(image)?;
        Ok(globe)
    }

    pub fn texture(&self, image: &HtmlImageElement) -> Result<(), JsValue> {
        let gl = &self.gl;
        if gl.get_parameter(Gl::MAX_TEXTURE_SIZE)?.as_f64().unwrap_or_default() < image.natural_width() as f64 {
            return Err("Texture too large".into());
        }
        let tex = gl.create_texture().ok_or("No texture")?;
        gl.bind_texture(Gl::TEXTURE_2D, Some(&tex));
        gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_MIN_FILTER, Gl::LINEAR as i32);
        gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_WRAP_T, Gl::CLAMP_TO_EDGE as i32);
        gl.tex_image_2d_with_u32_and_u32_and_html_image_element(
            Gl::TEXTURE_2D,
            0,
            Gl::RGB as i32,
            Gl::RGB,
            Gl::UNSIGNED_BYTE,
            image,
        )?;
        Ok(())
    }

    pub fn reveal(&self, share: f64) {
        self.gl.uniform1f(self.hidden.as_ref(), (1. - share) as f32);
    }

    pub fn map(&self, data: &[f32], slots: &[i32], zoom: f64) {
        self.gl.uniform1iv_with_i32_array(self.slots.as_ref(), slots);
        self.gl.uniform4fv_with_f32_array(self.tiles.as_ref(), data);
        self.gl.uniform1f(self.blend.as_ref(), ((zoom - 5.) / 3.).clamp(0., 1.) as f32);
    }

    pub fn render(&self, view: View, w: f64, h: f64, r: f64) {
        let scale = web_sys::window().unwrap().device_pixel_ratio().min(2.);
        let (width, height) = ((w * scale) as u32, (h * scale) as u32);
        if (self.canvas.width(), self.canvas.height()) != (width, height) {
            self.canvas.set_width(width);
            self.canvas.set_height(height);
            self.gl.viewport(0, 0, width as i32, height as i32);
        }
        self.gl.uniform3f(self.viewport.as_ref(), width as f32, height as f32, (r * scale) as f32);
        self.gl.uniform2f(self.center.as_ref(), view.lat as f32, view.lon as f32);
        self.gl.draw_arrays(Gl::TRIANGLES, 0, 3);
    }
}
