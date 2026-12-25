#version 440

layout(location = 0) in vec2 qt_TexCoord0;
layout(location = 0) out vec4 fragColor;

layout(std140, binding = 0) uniform buf {
    mat4 qt_Matrix;
    float qt_Opacity;
    float radius;
    float itemWidth;
    float itemHeight;
    float uvScaleX;
    float uvScaleY;
    float zoom;
    float dpr;
    vec4 qt_SubRect_source;
};

layout(binding = 1) uniform sampler2D source;

void main() {
    vec2 itemSize = vec2(itemWidth, itemHeight);
    vec2 uvScale = vec2(uvScaleX, uvScaleY);
    vec2 halfSize = max(itemSize * 0.5, vec2(0.001));
    float r = clamp(radius, 0.0, min(halfSize.x, halfSize.y));
    vec2 p = (qt_TexCoord0 - 0.5) * itemSize;
    vec2 q = abs(p) - halfSize + vec2(r);
    float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
    float aa = 0.5 / max(dpr, 1.0);
    float mask = 1.0 - smoothstep(-aa, aa, d);

    vec2 centered = (qt_TexCoord0 - 0.5) * (uvScale / max(zoom, 0.001)) + 0.5;
    vec2 uv = clamp(centered, 0.0, 1.0);
    vec2 atlasUv = qt_SubRect_source.xy + qt_SubRect_source.zw * uv;
    vec4 tex = texture(source, atlasUv);

    fragColor = tex * (mask * qt_Opacity);
}
