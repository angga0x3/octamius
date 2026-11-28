import type { GroupDto, HostDto } from "../../lib/types";

interface Station {
  host: HostDto;
  x: number;
  y: number;
  transit: boolean;
  spur: boolean;
}

interface Props {
  hosts: HostDto[];
  groups: GroupDto[];
  selectedId: string | null;
  onSelect: (id: string) => void;
  onOpen: (id: string) => void;
}

const WIDTH = 1080;
const TOP = 80;
const ROW = 148;
const ORIGIN_X = 64;

export function RouteMap({ hosts, groups, selectedId, onSelect, onOpen }: Props) {
  const rows = groups.filter((group) => hosts.some((host) => host.groupId === group.id));
  const height = TOP + Math.max(1, rows.length) * ROW + 40;
  const originY = TOP + ((Math.max(1, rows.length) - 1) * ROW) / 2;

  const stations = new Map<string, Station>();
  const paths: Array<{ d: string; color: string; delay: number }> = [];
  const labels: Array<{ x: number; y: number; code: string; name: string; color: string }> = [];

  rows.forEach((group, rowIndex) => {
    const y = TOP + rowIndex * ROW;
    const members = hosts.filter((host) => host.groupId === group.id);
    const transitIds = new Set(
      members.flatMap((host) => host.jumpHostIds).filter((id) => members.some((m) => m.id === id)),
    );
    const main = members.filter((host) => !host.jumpHostIds.some((id) => members.some((m) => m.id === id)));
    const ordered = [...main].sort(
      (a, b) => Number(transitIds.has(b.id)) - Number(transitIds.has(a.id)),
    );
    const spurs = members.filter((host) => !ordered.includes(host));

    const startX = 250;
    const gap = ordered.length > 1 ? Math.min(180, (WIDTH - startX - 250) / (ordered.length - 1)) : 0;
    const endX = startX + Math.max(0, ordered.length - 1) * gap + (ordered.length > 0 ? 60 : 140);

    ordered.forEach((host, index) => {
      stations.set(host.id, {
        host,
        x: startX + index * gap,
        y,
        transit: transitIds.has(host.id),
        spur: false,
      });
    });

    const spurCount = new Map<string, number>();
    spurs.forEach((host) => {
      const via = host.jumpHostIds
        .map((id) => stations.get(id))
        .find((station): station is Station => Boolean(station));
      const base = via ?? { x: startX, y };
      const seen = (spurCount.get(`${base.x}`) ?? 0) + 1;
      spurCount.set(`${base.x}`, seen);
      const offset = 46 * seen;
      stations.set(host.id, {
        host,
        x: base.x + offset + 90,
        y: base.y + offset,
        transit: false,
        spur: true,
      });
      paths.push({
        d: `M${base.x} ${base.y} L${base.x + offset} ${base.y + offset} H${base.x + offset + 90}`,
        color: group.color,
        delay: 0.4 + rowIndex * 0.12,
      });
    });

    paths.unshift({
      d: `M${ORIGIN_X + 18} ${originY} C${ORIGIN_X + 72} ${originY} ${ORIGIN_X + 72} ${y} ${ORIGIN_X + 130} ${y} H${endX}`,
      color: group.color,
      delay: rowIndex * 0.12,
    });

    labels.push({
      x: endX + 42,
      y: y + 4,
      code: group.code,
      name: group.name.toUpperCase(),
      color: group.color,
    });
  });

  return (
    <>
      <svg className="map" viewBox={`0 0 ${WIDTH} ${height}`} role="group" aria-label="Peta rute host">
        {paths.map((path, index) => (
          <path
            key={`${path.d}-${index}`}
            className="draw"
            d={path.d}
            style={{ stroke: path.color, animationDelay: `${path.delay}s` }}
          />
        ))}

        <g>
          <rect x={ORIGIN_X - 18} y={originY - 18} width="36" height="36" rx="8" fill="var(--bone)" />
          <path
            d={`M${ORIGIN_X - 8} ${originY + 5} h5 l5 -10 h6`}
            fill="none"
            stroke="var(--ink-0)"
            strokeWidth="2.4"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
          <text x={ORIGIN_X} y={originY + 38} textAnchor="middle" className="m">
            ANDA
          </text>
        </g>

        {labels.map((label) => (
          <g key={label.code + label.name}>
            <rect x={label.x - 32} y={label.y - 15} width="22" height="22" rx="5" fill={label.color} />
            <text x={label.x - 21} y={label.y + 1} textAnchor="middle" className="lc">
              {label.code}
            </text>
            <text x={label.x} y={label.y + 1} className="m">
              {label.name}
            </text>
          </g>
        ))}

        {[...stations.values()].map((station) => {
          const { host } = station;
          const group = station.host.groupId
            ? groups.find((row) => row.id === station.host.groupId)
            : undefined;
          const color = group?.color ?? "var(--bone-3)";
          const labelY = station.spur ? station.y + 30 : station.y - 30;
          return (
            <g
              key={host.id}
              className="stn-g"
              role="button"
              tabIndex={0}
              aria-selected={selectedId === host.id}
              aria-label={`${host.label}, ${host.hostname}`}
              onClick={() => onSelect(host.id)}
              onDoubleClick={() => onOpen(host.id)}
              onKeyDown={(event) => {
                if (event.key === "Enter") onOpen(host.id);
                if (event.key === " ") {
                  event.preventDefault();
                  onSelect(host.id);
                }
              }}
            >
              <circle className="hit" cx={station.x} cy={station.y} r={24} />
              <circle
                className="ring"
                cx={station.x}
                cy={station.y}
                r={station.transit ? 17 : 14}
                stroke={color}
              />
              <circle
                className="node"
                cx={station.x}
                cy={station.y}
                r={station.transit ? 10 : 7.5}
                stroke={station.transit ? "var(--bone)" : color}
              />
              {station.transit ? (
                <circle cx={station.x} cy={station.y} r={4} fill={color} />
              ) : null}
              <text x={station.x} y={labelY} textAnchor="middle">
                {host.label}
              </text>
              <text x={station.x} y={labelY + 13} textAnchor="middle" className="m">
                {host.hostname}
              </text>
            </g>
          );
        })}
      </svg>
      <div className="maplegend">
        <span>
          <svg width="16" height="16" aria-hidden="true">
            <circle cx="8" cy="8" r="5.5" fill="none" stroke="var(--bone-3)" strokeWidth="2.5" />
          </svg>
          host
        </span>
        <span>
          <svg width="18" height="18" aria-hidden="true">
            <circle cx="9" cy="9" r="7" fill="none" stroke="var(--bone)" strokeWidth="2.5" />
            <circle cx="9" cy="9" r="3" fill="var(--bone-3)" />
          </svg>
          transit (jump host)
        </span>
        <span className="sp" />
        <span>klik = pilih · Enter / klik-ganda = rencana koneksi</span>
      </div>
    </>
  );
}