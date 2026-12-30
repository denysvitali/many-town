// WGS84 ellipsoid & local tangent frame math matching crates/map-format/src/geo.rs
// and crates/map-render/src/view.rs so Three.js aligns sub-millimetre with map-render.

export const WGS84_A = 6_378_137.0;
export const WGS84_E2 = 6.694_379_990_141_316_5e-3;
const DEG2RAD = Math.PI / 180;
const RAD2DEG = 180 / Math.PI;

export function wrapAngleDeg(deg) {
  return ((((deg + 180) % 360) + 360) % 360) - 180;
}

/** Earth-centred, Earth-fixed coordinates [x, y, z] in metres from WGS84 degrees & elevation. */
export function ecef(latDeg, lonDeg, heightM) {
  const lat = latDeg * DEG2RAD;
  const lon = lonDeg * DEG2RAD;
  const sinLat = Math.sin(lat);
  const cosLat = Math.cos(lat);
  const n = WGS84_A / Math.sqrt(1 - WGS84_E2 * sinLat * sinLat);
  return [
    (n + heightM) * cosLat * Math.cos(lon),
    (n + heightM) * cosLat * Math.sin(lon),
    (n * (1 - WGS84_E2) + heightM) * sinLat,
  ];
}

/** Unit vectors [east, up, south] in ECEF at (latDeg, lonDeg): map-render's +X, +Y, +Z. */
export function axes(latDeg, lonDeg) {
  const lat = latDeg * DEG2RAD;
  const lon = lonDeg * DEG2RAD;
  const slat = Math.sin(lat);
  const clat = Math.cos(lat);
  const slon = Math.sin(lon);
  const clon = Math.cos(lon);
  return [
    [-slon, clon, 0],
    [clat * clon, clat * slon, slat],
    [slat * clon, slat * slon, -clat],
  ];
}

/**
 * Local tangent frame matching `map_render::Pose`.
 * `relative(latDeg, lonDeg, heightM)` returns [east, up, south] metres from the pose origin,
 * which is Three.js world space when the Three.js camera sits at (0, 0, 0).
 */
export function createPose(latDeg, lonDeg, heightM) {
  const origin = ecef(latDeg, lonDeg, heightM);
  const [east, up, south] = axes(latDeg, lonDeg);
  return {
    origin,
    axes: [east, up, south],
    relative(tLat, tLon, tHeight) {
      const p = ecef(tLat, tLon, tHeight);
      const dx = p[0] - origin[0];
      const dy = p[1] - origin[1];
      const dz = p[2] - origin[2];
      return [
        dx * east[0] + dy * east[1] + dz * east[2],
        dx * up[0] + dy * up[1] + dz * up[2],
        dx * south[0] + dy * south[1] + dz * south[2],
      ];
    },
  };
}

/** Metres per radian northward and eastward at (latDeg, heightM), matching Camera::scale. */
export function metersPerRad(latDeg, heightM = 400) {
  const lat = latDeg * DEG2RAD;
  const sinLat = Math.sin(lat);
  const w = 1 - WGS84_E2 * sinLat * sinLat;
  const mNorth = (WGS84_A * (1 - WGS84_E2)) / Math.pow(w, 1.5) + heightM;
  const mEast = (WGS84_A / Math.sqrt(w) + heightM) * Math.cos(lat);
  return [mNorth, mEast];
}

/** Advance (latDeg, lonDeg) by (eastM, southM) metres on the ellipsoid. */
export function stepGeo(latDeg, lonDeg, eastM, southM, heightM = 400) {
  const [mNorth, mEast] = metersPerRad(latDeg, heightM);
  const lat = Math.max(-85, Math.min(85, latDeg - (southM / mNorth) * RAD2DEG));
  const lon = wrapAngleDeg(lonDeg + (eastM / Math.max(mEast, 1)) * RAD2DEG);
  return { lat, lon };
}

/** Local horizontal offset [eastM, southM] from (lat0, lon0) to (lat1, lon1). */
export function deltaGeo(lat0, lon0, lat1, lon1, heightM = 400) {
  const [mNorth, mEast] = metersPerRad(lat0, heightM);
  const dLat = (lat1 - lat0) * DEG2RAD;
  const dLon = wrapAngleDeg(lon1 - lon0) * DEG2RAD;
  return [dLon * mEast, -dLat * mNorth];
}

export function distanceM(lat0, lon0, lat1, lon1) {
  const [e, s] = deltaGeo(lat0, lon0, lat1, lon1);
  return Math.hypot(e, s);
}

/** Bearing clockwise from north in degrees [0, 360) from point 0 to point 1. */
export function headingTo(lat0, lon0, lat1, lon1) {
  const [e, s] = deltaGeo(lat0, lon0, lat1, lon1);
  return ((Math.atan2(e, -s) * RAD2DEG) + 360) % 360;
}

/**
 * Three.js camera Euler angles (order = 'YXZ') matching `map_render::View`
 * with clockwise-from-north `headingDeg` and up-from-horizon `pitchDeg`.
 */
export function cameraEuler(headingDeg, pitchDeg) {
  return {
    order: "YXZ",
    x: pitchDeg * DEG2RAD,
    y: -headingDeg * DEG2RAD,
    z: 0,
  };
}
