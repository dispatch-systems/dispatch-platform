import {
  Building2,
  Calendar,
  Eye,
  Plug,
  RefreshCw,
  Settings,
  Shield,
  Users,
  type LucideIcon,
} from 'lucide-react';
import type { AuditArea } from '../../api/index.js';

/** The log's areas in the order their filters show, each with its label and icon. */
export const areas: [AuditArea, string, LucideIcon][] = [
  ['team', 'Team', Users],
  ['roles', 'Roles', Shield],
  ['collections', 'Collections', RefreshCw],
  ['schedules', 'Schedules', Calendar],
  ['connections', 'Connections', Plug],
  ['access', 'Access', Eye],
  ['dsps', 'DSPs', Building2],
  ['settings', 'Settings', Settings],
];
