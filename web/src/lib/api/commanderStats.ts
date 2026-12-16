import { request } from './client'
import type { CommanderLandscape } from './generated'

// ---------- Commander landscape (public) ----------
//
// `GET /api/games/{game}/stats/commander`: how many cards can lead a Commander deck in each of
// the 32 colour identities and how that grew by year of first printing, each identity's most
// popular commanders by EDHREC's global rank, the Commander Spellbook combo database by
// identity / bracket tag / most-combo'd card, and the Game Changers list. No parameters and
// the same for every visitor, so it is CDN + ETag cached like the rest of the catalog. A
// dataset the server hasn't loaded answers `available: false` (or `ranked_available: false`),
// never zeros to be read as "none".

export type {
  ComboBracketCount,
  ComboCardCount,
  ComboIdentityCount,
  CommanderComboStats,
  CommanderCounts,
  CommanderIdentity,
  CommanderLandscape,
  GameChangerCard,
  GameChangerList,
  RankedCommander,
} from './generated'

export function commanderLandscapePath(game: string): string {
  return `/api/games/${encodeURIComponent(game)}/stats/commander`
}

export function getCommanderLandscape(
  game: string,
  signal?: AbortSignal,
): Promise<CommanderLandscape> {
  return request<CommanderLandscape>(commanderLandscapePath(game), { signal })
}
