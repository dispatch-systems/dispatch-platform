// Fictional routes for the local dashboard only. Positions, addresses and tracking IDs
// are generated here, independently of any DSP, from the streets on the bundled demo map.
import type { LiveDriver, LiveParcel, LivePoint, LiveRouteDetail, LiveStop } from '../api/index.js';
import streetLines from './map/streets.json';

const first =
  'Devon Priya Luis Hannah Terrence Mei Caleb Ximena Omar Grace Andre Kayla Simone Omar Mae Rowan Kelly Noah Eli Rob Jo Blake Casey Morgan'.split(
    ' ',
  );
const last =
  'Whitaker Raman Cordero Boyle Oakes Tanaka Norris Duarte Haddad Linden Murphy Kim Bennett Taylor Nguyen Carter Coleman Diaz Patel Costa Lee Adams Ramos Martin Jones'.split(
    ' ',
  );
const minute = 60_000;

function position(x: number, y: number): LivePoint {
  return {
    longitude: (x / 16384) * 360 - 180,
    latitude: (Math.atan(Math.sinh(Math.PI * (1 - (2 * y) / 16384))) * 180) / Math.PI,
  };
}
const streets = streetLines.map(([name, x, y, u, v]) => ({
  name: String(name),
  x: Number(x),
  y: Number(y),
  dx: Number(u) - Number(x),
  dy: Number(v) - Number(y),
}));
type Street = (typeof streets)[number];
function along(road: Street, t: number, side = 0) {
  const offset = (side * 0.005) / Math.hypot(road.dx, road.dy);
  return position(road.x + road.dx * t + road.dy * offset, road.y + road.dy * t - road.dx * offset);
}
const starting: Street[] = [];
for (const road of streets) {
  const point = along(road, 0.5);
  if (
    starting.every((other) => {
      const here = along(other, 0.5);
      return Math.hypot(here.latitude - point.latitude, here.longitude - point.longitude) > 0.0022;
    })
  )
    starting.push(road);
}
const counts = (n: number) => 1 + Number(n % 3 === 1) + Number(n % 7 === 0) + Number(n % 13 === 0);
function offsetFeet(origin: LivePoint, northFeet: number, eastFeet: number): LivePoint {
  const lat = origin.latitude + northFeet / 364_000;
  const lng = origin.longitude + eastFeet / (364_000 * Math.cos((origin.latitude * Math.PI) / 180));
  return { latitude: lat, longitude: lng };
}

function stopsFor(driver: LiveDriver, road: Street, now: number): LiveStop[] {
  const nearby = streets
    .slice()
    .sort(
      (a, b) => Math.hypot(a.x - road.x, a.y - road.y) - Math.hypot(b.x - road.x, b.y - road.y),
    );
  const index = Number(driver.id.slice(5));
  return Array.from({ length: driver.total }, (_, j) => {
    const number = j + 1;
    const rank = number - driver.completed - 1;
    // Two units at the same entrance, one with a delivery issue.
    const distance = Math.abs(number === 41 ? rank - 1 : rank);
    const street = nearby[Math.floor(distance / 4)]!;
    const onRoad = distance % 4;
    const issue = [40, 46, 69].includes(number);
    const when = now + (rank * 3 + 1) * minute;
    const stopPoint = along(street, 0.15 + onRoad * 0.22, rank < 0 ? -1 : 1);
    const angle = ((number * 53 + index * 17) % 360) * (Math.PI / 180);
    const scanDist = issue || number % 19 === 0 ? 145 + (number % 35) : 26 + ((number * 11) % 32);
    const packages: LiveParcel[] = Array.from({ length: counts(number) }, (_, k) => {
      const id = String(550000000000 + index * 100000 + number * 197 + k);
      const failed = issue && k === 0;
      const spread = number % 5 === 0 && k > 0 ? angle + 0.9 : angle;
      const dist = number % 5 === 0 && k > 0 ? scanDist + 28 : scanDist;
      return {
        id,
        tracking: 'TBA' + id,
        order: '113-' + id.slice(0, 7) + '-00' + id.slice(7),
        status: failed ? 'issue' : rank < 0 ? 'delivered' : 'left',
        reason: failed
          ? number === 69
            ? 'Business closed'
            : number === 46
              ? 'Access problem'
              : 'Customer unavailable'
          : null,
        startAt: when - 120 * minute,
        endAt: when + 120 * minute,
        executedAt: rank < 0 ? when : null,
        position:
          rank < 0 ? offsetFeet(stopPoint, Math.sin(spread) * dist, Math.cos(spread) * dist) : null,
        task: 'Delivery',
      };
    });
    return {
      id: driver.id + '-' + number,
      number,
      address: 216 + number * 11 + ' ' + street.name,
      position: stopPoint,
      plannedAt: when + Number(driver.delta ?? 0) * 3 * minute,
      expectedAt: rank < 0 ? null : when,
      packages,
    };
  });
}
export function demo(now: number) {
  const drivers = Array.from({ length: 74 }, (_, i): LiveDriver => {
    const total = i === 0 ? 168 : 138 + ((i * 7) % 42),
      completed = i >= 69 ? total : 102 + ((i * 3) % 27);
    const delta =
      completed === total ? null : i < 16 ? -10 - (i % 11) : i < 35 ? -1 - (i % 9) : 1 + (i % 14);
    const count = (n: number) =>
      Array.from({ length: n }, (_, j) => counts(j + 1)).reduce((a, b) => a + b, 0);
    return {
      id: 'demo-' + i,
      name: first[i % first.length] + ' ' + last[i % last.length],
      route: 'CX' + (101 + i),
      van: String(11 + i),
      phone: String(4853 + i),
      position: along(starting[i % starting.length]!, 0.5),
      pace: completed === total ? 'COMPLETE' : null,
      delta,
      completed,
      total,
      packages: count(total),
      delivered: count(completed) - 3,
      issues: 3,
      finishAt: now + (total - completed) * minute * 3,
    };
  });
  function route(driver: LiveDriver): LiveRouteDetail {
    const road = starting[drivers.indexOf(driver) % starting.length]!;
    return { id: driver.id, updatedAt: now, stops: stopsFor(driver, road, now) };
  }
  return { drivers, route, updatedAt: now };
}
