import type { SettingDef } from '../inventory/settings'

/** When a value of a media server is a problem. Only its checks have these;
 * folders and rules do not. */
export const MEDIA_LEVELS: SettingDef[] = [
  { key: 'levels.media_cpu_pct', name: 'CPU', about: '', kind: 'levels', unit: '%', side: 'high' },
  { key: 'levels.media_memory_pct', name: 'Memory', about: '', kind: 'levels', unit: '%', side: 'high' },
  { key: 'levels.media_storage_pct', name: 'Space used', about: '', kind: 'levels', unit: '%', side: 'high', fills: true },
  { key: 'levels.media_errors', name: 'Errors in 24 hours', about: '', kind: 'levels', unit: '', side: 'high' },
  { key: 'levels.media_playback_problems', name: 'Playback problems', about: '', kind: 'levels', unit: '', side: 'high' },
]
