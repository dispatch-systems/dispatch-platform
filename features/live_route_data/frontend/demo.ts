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
const counts = (n: number, driver: number) =>
  driver === 0 && n === 104
    ? 35
    : n === 42
      ? 10
      : 1 + Number(n % 3 === 1) + Number(n % 7 === 0) + Number(n % 13 === 0);
function offsetFeet(origin: LivePoint, northFeet: number, eastFeet: number): LivePoint {
  const lat = origin.latitude + northFeet / 364_000;
  const lng = origin.longitude + eastFeet / (364_000 * Math.cos((origin.latitude * Math.PI) / 180));
  return { latitude: lat, longitude: lng };
}

const demoTotes = [
  'AP-O-4019-019-YLO',
  'Green 118',
  'Orange 312',
  'AR-B-2197-197-YLO',
  'Black 109',
];
const demoOutcomes = [
  'DELIVERED_TO_DOORSTEP',
  'DELIVERED_TO_PORCH',
  'DELIVERED_TO_MAIL_ROOM',
  'DELIVERED_TO_RECEPTIONIST',
  'DELIVERED_TO_GARAGE',
];
const retryReasons = [
  'CUSTOMER_UNAVAILABLE',
  'NO_SECURE_LOCATION',
  'ADDRESS_NOT_FOUND',
  'DOG_ON_PROPERTY',
  'LOCKER_FULL',
];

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
    const bulk = number === 42;
    const when = now + (rank * 3 + 1) * minute;
    const stopPoint = along(street, 0.15 + onRoad * 0.22, rank < 0 ? -1 : 1);
    const angle = ((number * 53 + index * 17) % 360) * (Math.PI / 180);
    const scanDist = issue || number % 19 === 0 ? 145 + (number % 35) : 26 + ((number * 11) % 32);
    const baseNum = 216 + number * 11;
    const baseAddr = `${baseNum} ${street.name}`;
    const campus = index === 0 && number === 104;
    const pkgCount = counts(number, index);
    const packages: LiveParcel[] = Array.from({ length: pkgCount }, (_, k) => {
      const id = String(550000000000 + index * 100000 + number * 197 + k);
      const missing = number === 46 && k === 1 && index % 2 === 0;
      const failed = (issue && k === 0) || missing;
      const spread = number % 5 === 0 && k > 0 ? angle + 0.9 : angle;
      const dist = number % 5 === 0 && k > 0 ? scanDist + 28 : scanDist;
      const locIdx = campus
        ? k === 0
          ? 0
          : k < 10
            ? 1
            : 2 + Math.floor((k - 10) / 3)
        : bulk
          ? k < 5
            ? 0
            : k < 8
              ? 1
              : 2
          : pkgCount > 2 && k === pkgCount - 1
            ? 1
            : 0;
      const addr = bulk
        ? locIdx === 0
          ? `${baseAddr}, Mailroom`
          : locIdx === 1
            ? `${baseAddr}, Ste 204`
            : `${baseAddr}, Ste 310`
        : locIdx === 1
          ? `${baseNum + 4} ${street.name}`
          : baseAddr;
      const locPlanned =
        locIdx === 0
          ? stopPoint
          : locIdx === 1
            ? offsetFeet(stopPoint, 48, 22)
            : offsetFeet(stopPoint, -36, -42);
      const notes =
        bulk && k < 5
          ? ['Drop all mailroom parcels inside locker alcove.']
          : bulk && k >= 5 && k < 8
            ? ['Call at intercom for buzzer access.']
            : number === 69
              ? ['Deliver to loading dock around back; office closes at 3 PM sharp.']
              : number % 9 === 0 && k === 0
                ? ['Leave out of sight of the street, behind the porch pillar.']
                : [];
      const accessCodes = bulk && k < 5 ? ['#4482'] : number === 46 ? ['*1940#'] : [];
      const tote =
        k === pkgCount - 1 && pkgCount > 2
          ? null
          : demoTotes[(Math.floor(number / 8) + (k >= 5 ? 1 : 0)) % demoTotes.length]!;
      const locAngle = angle + locIdx * 1.15;
      const locDist =
        bulk && locIdx === 1 ? 142 : locIdx > 0 ? 34 + ((number * 7 + locIdx * 19) % 28) : dist;
      return {
        id,
        tracking: 'TBA' + id,
        addressId: `${driver.id}-${number}-loc-${locIdx}`,
        address: campus ? baseAddr : addr,
        plannedPosition: campus
          ? offsetFeet(stopPoint, (Math.floor(locIdx / 4) - 1) * 85, ((locIdx % 4) - 1.5) * 80)
          : locPlanned,
        driverAid: String(100 + ((number * 3 + k) % 899)).padStart(3, '0'),
        tote: number === 103 ? 'NA_HA-DB-3318_GRN' : tote,
        notes: campus ? ['Northside Learning Center · Warehouse and receiving'] : notes,
        accessCodes,
        animal: number % 17 === 0 || number === 40,
        detailsLoaded: true,
        status: failed ? 'issue' : rank < 0 ? 'delivered' : rank === 0 ? 'picked_up' : 'left',
        exception: missing
          ? 'missing'
          : !failed
            ? undefined
            : number === 69
              ? 'returned'
              : number === 46
                ? 'undeliverable'
                : 'reattemptable',
        reason: missing
          ? 'OBJECT_MISSING'
          : failed
            ? number === 69
              ? 'BUSINESS_CLOSED'
              : number === 46
                ? 'INACCESSIBLE_DELIVERY_LOCATION'
                : retryReasons[index % retryReasons.length]!
            : rank < 0
              ? demoOutcomes[(number + k) % demoOutcomes.length]!
              : null,
        startAt: when - 120 * minute,
        endAt: when + 120 * minute,
        executedAt: rank < 0 ? when : null,
        position:
          rank < 0
            ? offsetFeet(
                locPlanned,
                Math.sin(locIdx > 0 ? locAngle : spread) * locDist,
                Math.cos(locIdx > 0 ? locAngle : spread) * locDist,
              )
            : null,
        task: 'DROP_OFF',
      };
    });
    return {
      id: driver.id + '-' + number,
      number,
      address: baseAddr,
      position: stopPoint,
      plannedAt: campus ? when : when + Number(driver.delta ?? 0) * 3 * minute,
      expectedAt: rank < 0 ? null : when,
      packages,
    };
  });
}
function demoPace(index: number, complete: boolean) {
  if (complete) return { pace: 'COMPLETE', delta: null };
  if (index < 6) return { pace: 'BEHIND', delta: -8 - index };
  if (index < 11) return { pace: 'AT_RISK', delta: -1 - (index % 5) };
  if (index === 11) return { pace: 'ON_TIME', delta: 0 };
  return { pace: 'AHEAD', delta: 1 + (index % 14) };
}

export function demo(now: number) {
  const drivers = Array.from({ length: 74 }, (_, i): LiveDriver => {
    const lastSeen = i % 17 === 1 || i === 10;
    const point = along(starting[i % starting.length]!, 0.5);
    const total = i === 0 ? 168 : 138 + ((i * 7) % 42),
      completed = i >= 69 ? total : 102 + ((i * 3) % 27);
    const { pace, delta } = demoPace(i, completed === total);
    const count = (n: number) =>
      Array.from({ length: n }, (_, j) => counts(j + 1, i)).reduce((a, b) => a + b, 0);
    return {
      id: 'demo-' + i,
      name: first[i % first.length] + ' ' + last[i % last.length],
      route: 'CX' + (101 + i),
      van: String(11 + i),
      phone: String(4853 + i),
      position: lastSeen ? null : point,
      lastKnown: lastSeen ? point : undefined,
      pace,
      planned: delta === null ? null : completed - delta,
      assists: [],
      delta,
      completed,
      total,
      packages: count(total),
      delivered: count(completed) - 3 - Number(i % 2 === 0),
      issues: 3 + Number(i % 2 === 0),
      remaining: count(total) - count(completed),
      assignmentAt: now,
      positionAt: now - (lastSeen ? 12 * minute : (i % 4 === 0 ? 135 : 25) * 1000),
      finishAt: now + (total - completed) * minute * 3,
    };
  });
  function route(driver: LiveDriver): LiveRouteDetail {
    const road = starting[drivers.indexOf(driver) % starting.length]!;
    return { cursor: 'demo', id: driver.id, updatedAt: now, stops: stopsFor(driver, road, now) };
  }
  return { drivers, route, updatedAt: now };
}
