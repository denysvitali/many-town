#version 300 es
precision highp float;
uniform sampler2D earth;
uniform vec3 viewport; // width, height, projected radius
uniform vec2 center;   // latitude, longitude in radians
out vec4 color;

float noiseAt(vec2 p) {
    vec3 q = fract(vec3(p.xyx) * vec3(.1031,.1030,.0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

void main() {
    vec2 p = (gl_FragCoord.xy - viewport.xy * .5) / viewport.z;
    float r = length(p);
    vec3 air = vec3(.18,.65,1.);
    if (r > 1.) {
        vec2 grid = gl_FragCoord.xy / 24.;
        float seed = noiseAt(floor(grid));
        vec2 jitter = vec2(noiseAt(floor(grid)+17.),noiseAt(floor(grid)-9.));
        vec2 delta = fract(grid) - (.2+.6*jitter);
        float star = smoothstep(.78,1.,seed) * exp(-350.*dot(delta,delta));
        vec3 sky = vec3(.015,.04,.095) + vec3(.025,.075,.15) * exp(-1.8*(r-1.));
        color = vec4(sky + star*.75 + air*(.5*exp(-55.*(r-1.)) + .12*exp(-9.*(r-1.))), 1.);
        return;
    }
    vec3 n = vec3(p,sqrt(max(0.,1.-dot(p,p))));
    float s=sin(center.x), c=cos(center.x);
    float lon = center.y + atan(n.x, c*n.z - s*n.y);
    float lat = asin(clamp(c*n.y + s*n.z,-1.,1.));
    vec2 uv = vec2(.5 + lon/6.2831853, .5 - lat/3.14159265);
    vec3 surface = texture(earth,uv).rgb;
    // Saturated ocean, sunlit land and a thin scattering layer at the limb.
    float ocean = smoothstep(.05,.29,surface.b-surface.r);
    surface = mix(surface, surface * vec3(.22,1.16,1.32),ocean);
    surface = mix(vec3(dot(surface,vec3(.21,.72,.07))),surface,1.16);
    vec3 sun = normalize(vec3(-.48,.56,.86));
    float light = smoothstep(-.52,.83,dot(n,sun));
    float shine = pow(max(0.,dot(n,normalize(sun+vec3(0.,0.,1.)))),45.);
    vec3 lit = surface*(.39+.77*light) + vec3(.15,.33,.38)*shine*ocean;
    color = vec4(lit + air*(.52*pow(1.-n.z,3.)+.24*pow(1.-n.z,12.)),1.);
}
