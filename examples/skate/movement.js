import { stepGeo } from "./geo.js";

const RAD = Math.PI / 180;
export const RADIUS = 0.55;

export function controls(keys) {
  const left = keys.has("KeyA") || keys.has("ArrowLeft");
  const right = keys.has("KeyD") || keys.has("ArrowRight");
  const brake = keys.has("KeyS") || keys.has("ArrowDown");
  return {
    steer: Number(right) - Number(left),
    brake,
    push: !brake && (keys.has("KeyW") || keys.has("ArrowUp")),
    manual: !brake && keys.has("KeyQ"),
    grind: !brake && (keys.has("KeyE") || keys.has("ShiftLeft") || keys.has("ShiftRight")),
    ollie: keys.has("Space"),
  };
}

// Wheels roll along the board. Allow turning in place, including at a wall.
export function carve(player, input, dt) {
  let speed = Math.hypot(player.ve, player.vs);
  const turn = (145 - Math.min(65, speed * 4)) * (player.manual ? 0.65 : 1);
  player.heading = (player.heading + input.steer * turn * dt + 360) % 360;
  const east = Math.sin(player.heading * RAD);
  const south = -Math.cos(player.heading * RAD);
  const pushing = input.push && player.bailTimer <= 0;
  player.pushTimer = pushing ? player.pushTimer + dt * 7.5 : 0;
  if (input.brake) {
    speed = Math.max(0, speed - 18 * dt);
  } else if (speed > 0 || pushing) {
    const slope = east * player.slopeE + south * player.slopeS;
    const drag = player.paved ? 0.34 : 1.35;
    const accel = pushing ? (player.paved ? 10.5 : 7) : -0.4;
    speed = Math.max(0, Math.min(player.paved ? 16.5 : 11.5, speed + (accel - slope * 11.5 - drag * speed) * dt));
  }
  player.ve = east * speed;
  player.vs = south * speed;
}

// Ground, jumps and grinds all use the same checked path. Sweep again after
// removing inward velocity so a second wall stops a slide at an inside corner.
export function move(map, player, dt, above) {
  let contact = null;
  for (let pass = 0; pass < 2; pass++) {
    const east = player.ve * dt;
    const south = player.vs * dt;
    const distance = Math.hypot(east, south);
    if (distance < 1e-6) break;
    const next = stepGeo(player.lat, player.lon, east, south, player.height);
    const hit = map.sweep(player.lat, player.lon, next.lat, next.lon, above, RADIUS);
    if (!hit || !map.groundAt(next.lat, next.lon, player.height + 1.5)) {
      player.ve = player.vs = 0;
      return null;
    }
    if (hit.fraction === 1) {
      Object.assign(player, next);
      break;
    }
    // Stay just on the free side of contact, including after reprojection.
    const t = Math.max(0, hit.fraction - 0.002 / distance);
    Object.assign(player, stepGeo(player.lat, player.lon, east * t, south * t, player.height));
    const impact = -(player.ve * hit.east + player.vs * hit.south);
    if (impact <= 0) {
      player.ve = player.vs = 0;
      return null;
    }
    player.ve += hit.east * impact;
    player.vs += hit.south * impact;
    contact = { ...hit, impact };
    dt *= 1 - hit.fraction;
  }
  return contact;
}
