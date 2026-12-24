import { SearchInput } from '../../../core/shell/frontend/ui/index.js';
import type { VehicleClass } from './dvic.js';

export function DvicFilters({
  query,
  vehicles,
  onQueryChange,
  onVehiclesChange,
}: {
  query: string;
  vehicles: VehicleClass;
  onQueryChange: (query: string) => void;
  onVehiclesChange: (vehicles: VehicleClass) => void;
}) {
  return (
    <div className="dvic-filters">
      <SearchInput
        label="Search drivers"
        placeholder="Search drivers…"
        value={query}
        onChange={onQueryChange}
      />
      <select
        aria-label="Vehicle type"
        value={vehicles}
        onChange={(e) => onVehiclesChange(e.target.value as VehicleClass)}
      >
        <option value="">All vehicles</option>
        <option value="dot">DOT</option>
        <option value="non-dot">Non-DOT</option>
      </select>
      <span className="dvic-minimums">
        Minimums: Non-DOT (Cargo Van, CDV, EDV) · 1m 30s &nbsp; DOT (Step Van) · 5m
      </span>
    </div>
  );
}
