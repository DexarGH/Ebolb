#version 450
layout(set = 0, binding = 0) uniform sampler2D tex;
layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 out_color;

void main() {
    vec2 step = 1.0 / vec2(textureSize(tex, 0)) * 8.0;
    vec4 c = texture(tex, v_uv) * 0.25;
    c += texture(tex, v_uv + vec2( step.x, 0.0)) * 0.125;
    c += texture(tex, v_uv + vec2(-step.x, 0.0)) * 0.125;
    c += texture(tex, v_uv + vec2(0.0,  step.y)) * 0.125;
    c += texture(tex, v_uv + vec2(0.0, -step.y)) * 0.125;
    c += texture(tex, v_uv + vec2( step.x,  step.y)) * 0.0625;
    c += texture(tex, v_uv + vec2(-step.x,  step.y)) * 0.0625;
    c += texture(tex, v_uv + vec2( step.x, -step.y)) * 0.0625;
    c += texture(tex, v_uv + vec2(-step.x, -step.y)) * 0.0625;
    out_color = vec4(c.rgb, 1.0);
}
