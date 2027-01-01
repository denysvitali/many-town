#version 300 es
precision highp float;
uniform sampler2D earth;
uniform sampler2D atlas;
uniform vec4 tiles[36]; // centre relative to tile, world width, arrival fade
uniform int slots[36];
uniform float blend;
uniform float hiddenShare;
uniform vec3 viewport; // width, height, projected radius
uniform vec2 center;   // latitude, longitude in radians
out vec4 color;

float noiseAt(vec2 p) {
    vec3 q = fract(vec3(p.xyx) * vec3(.1031,.1030,.0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

void main() {
    if (hiddenShare > 0. && noiseAt(gl_FragCoord.xy + 71.) < hiddenShare) { color=vec4(0.); return; }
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
    float east = atan(n.x, c*n.z - s*n.y);
    float lon = center.y + east;
    // A fixed threshold per display pixel keeps the dissolve still on pause.
    float threshold = noiseAt(gl_FragCoord.xy);
    if (threshold < blend) {
        // Subtract in local coordinates to retain street precision at high zoom.
        float ds = c*n.y - s*dot(p,p)/(1.+n.z);
        float north = atanh(clamp(ds/(c*c-s*ds),-.999999,.999999));
        vec2 offset = vec2(east,-north)/6.2831853;
        for (int i=0; i<36; i++) {
            vec4 tile = tiles[i];
            if (tile.z == 0.) break;
            if (threshold >= blend*tile.w) continue;
            vec2 local = tile.xy + offset*tile.z;
            local.x = mod(local.x,tile.z);
            if (all(greaterThanEqual(local,vec2(0.))) && all(lessThan(local,vec2(1.)))) {
                int slot = slots[i];
                vec2 sampleAt = (vec2(slot%6,slot/6)+clamp(local,0.5/512.,1.-0.5/512.))/6.;
                color = textureLod(atlas,sampleAt,0.);
                return;
            }
        }
    }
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
