// Places on Earth and metres around them, on the WGS84 ellipsoid.
const A = 6378137, F = 1 / 298.257223563, E2 = F * (2 - F), RAD = Math.PI / 180

/** Degrees and metres to earth-centred metres. */
export function ecef(lat, lon, h = 0) {
  const [s, c] = [Math.sin(lat * RAD), Math.cos(lat * RAD)]
  const n = A / Math.sqrt(1 - E2 * s * s)
  return [(n + h) * c * Math.cos(lon * RAD), (n + h) * c * Math.sin(lon * RAD), (n * (1 - E2) + h) * s]
}

/** A flat frame that touches the Earth at a point: metres east and north. */
export function plane(lat, lon) {
  const o = ecef(lat, lon)
  const [sa, ca, so, co] = [Math.sin(lat * RAD), Math.cos(lat * RAD), Math.sin(lon * RAD), Math.cos(lon * RAD)]
  return (la, lo) => {
    const p = ecef(la, lo), [x, y, z] = [p[0] - o[0], p[1] - o[1], p[2] - o[2]]
    return [-so * x + co * y, -sa * co * x - sa * so * y + ca * z]
  }
}

/** The way back, for frames up to a few kilometres: metres to degrees. */
export function degrees(lat, lon, east, north) {
  const to = plane(lat, lon)
  let [la, lo] = [lat, lon]
  for (let i = 0; i < 5; i++) {
    const [e, n] = to(la, lo)
    la += (north - n) / 111_132
    lo += (east - e) / (111_320 * Math.cos(la * RAD))
  }
  return [la, lo]
}

/** Signed area, positive counterclockwise. */
export const area = ring => ring.reduce((sum, [x, y], i) => {
  const [u, v] = ring[(i + 1) % ring.length]
  return sum + (x * v - u * y) / 2
}, 0)

export function inside([x, y], ring) {
  let hit = false
  for (let i = 0, j = ring.length - 1; i < ring.length; j = i++) {
    const [[a, b], [c, d]] = [ring[i], ring[j]]
    if (b > y !== d > y && x < (c - a) * (y - b) / (d - b) + a) hit = !hit
  }
  return hit
}
