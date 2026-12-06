/**
 * WebGL2-accelerated SVGA framebuffer blitter for high-resolution 64-bit desktops (1024x768+).
 * Uploads dirty regions to a GPU RGBA8 texture and draws a fullscreen quad.
 */
export class WebGL2ScreenBlitter
{
    /**
     * @param {HTMLCanvasElement|OffscreenCanvas} canvas
     */
    constructor(canvas)
    {
        this.canvas = canvas;
        this.gl = canvas.getContext("webgl2", {
            alpha: false,
            antialias: false,
            depth: false,
            desynchronized: true,
        });
        this.width = 0;
        this.height = 0;
        this.texture = null;
        this.program = null;

        if(this.gl)
        {
            this._initGL();
        }
    }

    get isSupported()
    {
        return this.gl !== null;
    }

    _initGL()
    {
        const gl = this.gl;
        const vsSrc = `#version 300 es
            const vec2 pos[4] = vec2[](vec2(-1, 1), vec2(-1, -1), vec2(1, 1), vec2(1, -1));
            const vec2 uv[4] = vec2[](vec2(0, 0), vec2(0, 1), vec2(1, 0), vec2(1, 1));
            out vec2 v_uv;
            void main() {
                v_uv = uv[gl_VertexID];
                gl_Position = vec4(pos[gl_VertexID], 0.0, 1.0);
            }`;
        const fsSrc = `#version 300 es
            precision mediump float;
            uniform sampler2D u_tex;
            in vec2 v_uv;
            out vec4 outColor;
            void main() {
                outColor = vec4(texture(u_tex, v_uv).rgb, 1.0);
            }`;

        const compile = (type, src) => {
            const s = gl.createShader(type);
            gl.shaderSource(s, src);
            gl.compileShader(s);
            return s;
        };

        const prog = gl.createProgram();
        gl.attachShader(prog, compile(gl.VERTEX_SHADER, vsSrc));
        gl.attachShader(prog, compile(gl.FRAGMENT_SHADER, fsSrc));
        gl.linkProgram(prog);
        this.program = prog;

        this.texture = gl.createTexture();
        gl.bindTexture(gl.TEXTURE_2D, this.texture);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    }

    resize(width, height)
    {
        if(!this.gl || (this.width === width && this.height === height))
        {
            return;
        }
        const gl = this.gl;
        this.width = width;
        this.height = height;
        this.canvas.width = width;
        this.canvas.height = height;
        gl.viewport(0, 0, width, height);
        gl.bindTexture(gl.TEXTURE_2D, this.texture);
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, width, height, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
    }

    /**
     * @param {Uint8Array} rgbaPixels
     * @param {number} width
     * @param {number} height
     */
    present(rgbaPixels, width, height)
    {
        if(!this.gl) return false;
        this.resize(width, height);
        const gl = this.gl;
        gl.bindTexture(gl.TEXTURE_2D, this.texture);
        gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, width, height, gl.RGBA, gl.UNSIGNED_BYTE, rgbaPixels);
        gl.useProgram(this.program);
        gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
        return true;
    }
}
