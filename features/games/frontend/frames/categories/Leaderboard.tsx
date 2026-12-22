import { DailyLeaderboard } from '../../game/Leaderboard.js';
export function Leaderboard({ revision }: { revision: number }) {
  return <DailyLeaderboard revision={revision} game="categories" />;
}
