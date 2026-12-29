import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';

/* =====================================================================
   Exact IPC Types matching yap-core + src-tauri/src/commands.rs
   ===================================================================== */

export type ThemeMode = 'system' | 'light' | 'dark';
export type EngineMode = 'cloud' | 'local' | 'auto_fallback';
export type LanguageMode =
  | 'auto'
  | 'english'
  | 'hindi_devanagari'
  | 'hinglish_roman'
  | 'hinglish_to_english';
export type VibePreset = 'raw' | 'clean' | 'casual' | 'formal';
export type OverlayStyle = 'dynamic_notch' | 'bottom_pill';
export type HotkeyPreset = 'right_ctrl' | 'right_alt' | 'right_shift' | 'f5' | 'ctrl_space';
export type SnippetMatchMode = 'exact_utterance' | 'inline_phrase';
export type SettingsTab =
  | 'home'
  | 'talk'
  | 'insights'
  | 'dictionary'
  | 'snippets'
  | 'vibe'
  | 'history'
  | 'privacy';

export interface DictionaryEntryDto {
  term: string;
  phonetic_hint?: string | null;
}

export interface VoiceSnippetDto {
  id: string;
  trigger: string;
  replacement: string;
  enabled: boolean;
  match_mode: SnippetMatchMode;
}

export interface ImportSnippetDto {
  trigger: string;
  replacement: string;
  match_mode: SnippetMatchMode;
}

export interface HeatmapDayDto {
  date_ymd: string;
  words: number;
  count: number;
  level: number;
}

export interface VoiceProfileDto {
  unlock_target_words: number;
  unlocked: boolean;
  most_used_word: string | null;
  top_phrase: string | null;
  favorite_vibe: string | null;
  favorite_language: string | null;
  style_summary: string | null;
}

export interface AppCategoryUsageDto {
  category_id: string;
  label: string;
  percent: number;
  count: number;
}

export interface DictationInsightsDto {
  current_streak_days: number;
  longest_streak_days: number;
  total_words: number;
  total_dictations: number;
  total_speaking_secs: number;
  average_wpm: number;
  time_saved_minutes: number;
  heatmap: HeatmapDayDto[];
  voice_profile: VoiceProfileDto;
  apps_breakdown: AppCategoryUsageDto[];
  unique_app_count: number;
}

export interface AppConfigDto {
  engine: EngineMode;
  language: LanguageMode;
  output_language: string | null;
  vibe: VibePreset;
  per_app_vibes: Record<string, VibePreset>;
  overlay_style: OverlayStyle;
  stt_model: string;
  stt_base_url: string;
  llm_base_url: string;
  llm_model: string;
  llm_fallback_model: string | null;
  custom_cleanup_prompt: string | null;
  selected_microphone: string | null;
  history_enabled: boolean;
  indian_names_lexicon_enabled: boolean;
  dictionary: DictionaryEntryDto[];
  snippets: VoiceSnippetDto[];
  hold_shortcut_display: string;
  hold_shortcut_preset: string | null;
  theme: ThemeMode;
  onboarding_completed: boolean;
  display_name?: string | null;
  local_model_id?: string | null;
  local_idle_timeout_secs?: number;
  edit_mode_enabled?: boolean;
  voice_routing_enabled?: boolean;
  original_field_insertion_enabled?: boolean;
  uia_context_enabled?: boolean;
}

export interface LocalModelStatusDto {
  id: string;
  name: string;
  languages_label: string;
  license: string;
  approx_size_mb: number;
  recommended: boolean;
  installed: boolean;
  disk_bytes: number;
  active: boolean;
  sha256_verified: boolean;
}

export interface ModelDownloadProgressEvent {
  model_id: string;
  phase: 'downloading' | 'verifying' | 'extracting' | 'ready' | 'cancelled' | 'error';
  downloaded_bytes: number;
  total_bytes: number | null;
  message: string | null;
}

export interface LocalWorkerStatusDto {
  running: boolean;
  model_id: string | null;
  idle_timeout_secs: number;
}

export interface MacPermissionsDto {
  accessibility: boolean;
  input_monitoring: boolean;
  microphone: 'authorized' | 'denied' | 'not_determined' | 'unknown';
}

export interface AppStateDto {
  config: AppConfigDto;
  has_api_key: boolean;
  indian_names_count: number;
  paused: boolean;
  app_name: string;
  version: string;
  history_count: number;
  display_name: string;
  platform?: 'windows' | 'macos' | 'other';
  mac_permissions?: MacPermissionsDto | null;
}

export interface MicrophoneDto {
  name: string;
  is_default: boolean;
}

export interface HistoryEntryDto {
  id: number;
  created_at_epoch_ms: number;
  text: string;
  raw_text: string | null;
  target_app: string | null;
  vibe: string;
  language: string;
  duration_ms: number;
  stt_latency_ms: number;
  cleanup_latency_ms: number | null;
}

export interface ActionResultDto {
  ok: boolean;
  label: string;
}

export interface ApiKeyTestResultDto {
  ok: boolean;
  message: string;
}

export type ComponentStatus = 'ok' | 'degraded' | 'unavailable';

export interface ComponentHealthDto {
  name: string;
  status: ComponentStatus;
  detail: string;
}

export interface HealthReportDto {
  status: ComponentStatus;
  app_name: string;
  version: string;
  components: ComponentHealthDto[];
}

export interface FeatureFlagsDto {
  cloud_proxy: boolean;
  edit_mode: boolean;
  voice_routing: boolean;
  offline_stt: boolean;
  hinglish_to_english: boolean;
  uia_context_opt_in: boolean;
  auto_update_check: boolean;
}

export interface UpdateCheckResultDto {
  current_version: string;
  latest_version: string;
  update_available: boolean;
  release_url: string | null;
}

export interface MicLevelEvent {
  rms: number;
}

export interface HotkeyCapturedEvent {
  display: string | null;
  cancelled: boolean;
}

export interface UpdateTalkPayload {
  selected_microphone?: string | null;
  language?: string;
  overlay_style?: string;
  stt_model?: string;
  theme?: ThemeMode;
}

export interface UpdateAdvancedPayload {
  stt_base_url: string;
  llm_base_url: string;
  llm_model: string;
  llm_fallback_model: string | null;
  custom_cleanup_prompt: string | null;
}

export interface UpdatePowerPayload {
  edit_mode_enabled?: boolean;
  voice_routing_enabled?: boolean;
  original_field_insertion_enabled?: boolean;
  uia_context_enabled?: boolean;
}

/* =====================================================================
   Tauri Detection + Clean Browser Dev-Mode Fallback
   ===================================================================== */

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

const mockState: AppStateDto = {
  config: {
    engine: 'cloud',
    language: 'hinglish_to_english',
    output_language: null,
    vibe: 'clean',
    per_app_vibes: {
      'code.exe': 'raw',
      'whatsapp.exe': 'casual',
      'chrome.exe': 'formal'
    },
    overlay_style: 'dynamic_notch',
    stt_model: 'whisper-large-v3-turbo',
    stt_base_url: 'api.groq.com/openai/v1',
    llm_base_url: 'api.groq.com/openai/v1',
    llm_model: 'openai/gpt-oss-20b',
    llm_fallback_model: null,
    custom_cleanup_prompt: null,
    selected_microphone: null,
    history_enabled: true,
    indian_names_lexicon_enabled: true,
    dictionary: [
      { term: 'HushFlow', phonetic_hint: null },
      { term: 'Tauri', phonetic_hint: 'tory' },
      { term: 'Saksham', phonetic_hint: null }
    ],
    snippets: [
      {
        id: 'my-email',
        trigger: 'my email',
        replacement: 'user@example.com',
        enabled: true,
        match_mode: 'exact_utterance'
      },
      {
        id: 'repo-link',
        trigger: 'my github',
        replacement: 'github.com/example',
        enabled: true,
        match_mode: 'inline_phrase'
      }
    ],
    hold_shortcut_display: 'Right Ctrl',
    hold_shortcut_preset: 'right_ctrl',
    theme: 'system',
    onboarding_completed: false,
    display_name: 'Saksham',
    local_model_id: null,
    local_idle_timeout_secs: 300,
    edit_mode_enabled: true,
    voice_routing_enabled: true,
    original_field_insertion_enabled: false,
    uia_context_enabled: false
  },
  has_api_key: true,
  indian_names_count: 32847,
  paused: false,
  app_name: 'Yap',
  version: '0.1.0',
  history_count: 3,
  display_name: 'Saksham'
};

let mockHistory: HistoryEntryDto[] = [
  {
    id: 1,
    created_at_epoch_ms: Date.now() - 2 * 60_000,
    text: 'Dear Subramanian, I have updated the Phase 4 build and pushed the latest notes. Please take a look when free.',
    raw_text: 'subramanian ko bolna phase four build update kar diya hai aur notes push kar diye hain',
    target_app: 'chrome.exe',
    vibe: 'formal',
    language: 'hinglish_to_english',
    duration_ms: 4820,
    stt_latency_ms: 410,
    cleanup_latency_ms: 280
  },
  {
    id: 2,
    created_at_epoch_ms: Date.now() - 18 * 60_000,
    text: 'Reaching in 10 minutes, stuck slightly near the signal.',
    raw_text: 'das minute mein pahunch raha hoon signal pe atka hoon',
    target_app: 'whatsapp.exe',
    vibe: 'casual',
    language: 'hinglish_to_english',
    duration_ms: 2640,
    stt_latency_ms: 340,
    cleanup_latency_ms: 195
  },
  {
    id: 3,
    created_at_epoch_ms: Date.now() - 62 * 60_000,
    text: 'Check whether WS_EX_NOACTIVATE keeps focus in Notepad and VS Code during notch fade out.',
    raw_text: null,
    target_app: 'code.exe',
    vibe: 'raw',
    language: 'english',
    duration_ms: 3500,
    stt_latency_ms: 365,
    cleanup_latency_ms: null
  }
];

let mockMicTimer: number | null = null;
const mockListeners = new Map<string, Set<(payload: unknown) => void>>();

function emitMock(event: string, payload: unknown): void {
  const set = mockListeners.get(event);
  if (!set) return;
  for (const fn of set) fn(payload);
}

function cloneState(): AppStateDto {
  return JSON.parse(JSON.stringify(mockState)) as AppStateDto;
}

const PRESET_DISPLAY: Record<HotkeyPreset, string> = {
  right_ctrl: 'Right Ctrl',
  right_alt: 'Right Alt',
  right_shift: 'Right Shift',
  f5: 'F5',
  ctrl_space: 'Ctrl + Space'
};

function buildMockInsights(): DictationInsightsDto {
  const today = new Date();
  const heatmap: HeatmapDayDto[] = [];
  for (let i = 139; i >= 0; i--) {
    const d = new Date(today);
    d.setDate(today.getDate() - i);
    const y = d.getFullYear();
    const m = String(d.getMonth() + 1).padStart(2, '0');
    const day = String(d.getDate()).padStart(2, '0');
    const isRecent = i <= 4;
    const words = isRecent ? [42, 118, 86, 165, 95][4 - i] : 0;
    const count = isRecent ? [2, 6, 4, 8, 5][4 - i] : 0;
    const level = words === 0 ? 0 : words < 60 ? 1 : words < 100 ? 2 : words < 140 ? 3 : 4;
    heatmap.push({ date_ymd: `${y}-${m}-${day}`, words, count, level });
  }
  return {
    current_streak_days: 5,
    longest_streak_days: 5,
    total_words: 318,
    total_dictations: 25,
    total_speaking_secs: 142,
    average_wpm: 134,
    time_saved_minutes: 6,
    heatmap,
    voice_profile: {
      unlock_target_words: 500,
      unlocked: false,
      most_used_word: null,
      top_phrase: null,
      favorite_vibe: 'Clean',
      favorite_language: 'Hinglish → English',
      style_summary: null
    },
    apps_breakdown: [
      { category_id: 'code', label: 'Code & Terminal', percent: 40, count: 10 },
      { category_id: 'browser', label: 'Browser & AI', percent: 28, count: 7 },
      { category_id: 'messages', label: 'Messages', percent: 20, count: 5 },
      { category_id: 'email', label: 'Email', percent: 8, count: 2 },
      { category_id: 'docs', label: 'Documents', percent: 4, count: 1 },
      { category_id: 'other', label: 'Other apps', percent: 0, count: 0 }
    ],
    unique_app_count: 4
  };
}

/* =====================================================================
   IPC Command Wrappers
   ===================================================================== */

export async function getAppState(): Promise<AppStateDto> {
  if (isTauriRuntime()) return invoke<AppStateDto>('get_app_state');
  return cloneState();
}

export async function getInsights(): Promise<DictationInsightsDto> {
  if (isTauriRuntime()) return invoke<DictationInsightsDto>('get_insights');
  return buildMockInsights();
}

export async function listMicrophones(): Promise<MicrophoneDto[]> {
  if (isTauriRuntime()) return invoke<MicrophoneDto[]>('list_microphones');
  return [
    { name: 'Realtek Microphone Array', is_default: true },
    { name: 'Blue Yeti USB Microphone', is_default: false },
    { name: 'AirPods Pro (Hands-Free)', is_default: false }
  ];
}

export async function startMicTest(deviceName: string | null): Promise<void> {
  if (isTauriRuntime()) return invoke<void>('start_mic_test', { deviceName });
  if (mockMicTimer !== null) window.clearInterval(mockMicTimer);
  mockMicTimer = window.setInterval(() => {
    const rms = 0.08 + Math.random() * 0.52;
    emitMock('yap://mic-level', { rms });
  }, 60);
}

export async function stopMicTest(): Promise<void> {
  if (isTauriRuntime()) return invoke<void>('stop_mic_test');
  if (mockMicTimer !== null) {
    window.clearInterval(mockMicTimer);
    mockMicTimer = null;
  }
}

export async function beginHotkeyCapture(): Promise<void> {
  if (isTauriRuntime()) return invoke<void>('begin_hotkey_capture');
}

export async function cancelHotkeyCapture(): Promise<void> {
  if (isTauriRuntime()) return invoke<void>('cancel_hotkey_capture');
}

export async function setHotkeyPreset(preset: HotkeyPreset): Promise<AppStateDto> {
  if (isTauriRuntime()) return invoke<AppStateDto>('set_hotkey_preset', { preset });
  mockState.config.hold_shortcut_preset = preset;
  mockState.config.hold_shortcut_display = PRESET_DISPLAY[preset];
  emitMock('yap://state-changed', cloneState());
  return cloneState();
}

export async function updateTalkSettings(payload: UpdateTalkPayload): Promise<AppStateDto> {
  if (isTauriRuntime()) return invoke<AppStateDto>('update_talk_settings', { payload });
  if (payload.selected_microphone !== undefined) {
    mockState.config.selected_microphone = payload.selected_microphone;
  }
  if (payload.language !== undefined) {
    mockState.config.language = payload.language as LanguageMode;
  }
  if (payload.overlay_style !== undefined) {
    mockState.config.overlay_style = payload.overlay_style as OverlayStyle;
  }
  if (payload.stt_model !== undefined) {
    mockState.config.stt_model = payload.stt_model;
  }
  if (payload.theme !== undefined) {
    mockState.config.theme = payload.theme;
  }
  emitMock('yap://state-changed', cloneState());
  return cloneState();
}

export async function previewNotch(): Promise<void> {
  if (isTauriRuntime()) return invoke<void>('preview_notch');
}

export async function setVibe(vibe: VibePreset): Promise<AppStateDto> {
  if (isTauriRuntime()) return invoke<AppStateDto>('set_vibe', { vibe });
  mockState.config.vibe = vibe;
  emitMock('yap://state-changed', cloneState());
  return cloneState();
}

export async function setAppVibe(exe: string, vibe: string): Promise<AppStateDto> {
  if (isTauriRuntime()) return invoke<AppStateDto>('set_app_vibe', { exe, vibe });
  mockState.config.per_app_vibes[exe.trim().toLowerCase()] = vibe as VibePreset;
  emitMock('yap://state-changed', cloneState());
  return cloneState();
}

export async function removeAppVibe(exe: string): Promise<AppStateDto> {
  if (isTauriRuntime()) return invoke<AppStateDto>('remove_app_vibe', { exe });
  delete mockState.config.per_app_vibes[exe];
  emitMock('yap://state-changed', cloneState());
  return cloneState();
}

export async function addDictionaryWord(
  term: string,
  phoneticHint: string | null = null
): Promise<AppStateDto> {
  if (isTauriRuntime()) {
    return invoke<AppStateDto>('add_dictionary_word', { term, phoneticHint });
  }
  const clean = term.trim();
  if (clean && !mockState.config.dictionary.some((d) => d.term.toLowerCase() === clean.toLowerCase())) {
    mockState.config.dictionary.push({ term: clean, phonetic_hint: phoneticHint });
  }
  emitMock('yap://state-changed', cloneState());
  return cloneState();
}

export async function updateDictionaryWord(
  oldTerm: string,
  term: string,
  phoneticHint: string | null
): Promise<AppStateDto> {
  if (isTauriRuntime()) {
    return invoke<AppStateDto>('update_dictionary_word', { oldTerm, term, phoneticHint });
  }
  const clean = term.trim();
  if (clean) {
    mockState.config.dictionary = mockState.config.dictionary.map((d) =>
      d.term === oldTerm ? { term: clean, phonetic_hint: phoneticHint } : d
    );
  }
  emitMock('yap://state-changed', cloneState());
  return cloneState();
}

export async function importDictionaryWords(
  entries: DictionaryEntryDto[]
): Promise<AppStateDto> {
  if (isTauriRuntime()) {
    return invoke<AppStateDto>('import_dictionary_words', { entries });
  }
  for (const item of entries) {
    const clean = item.term.trim();
    if (!clean) continue;
    const idx = mockState.config.dictionary.findIndex(
      (d) => d.term.toLowerCase() === clean.toLowerCase()
    );
    const entry: DictionaryEntryDto = {
      term: clean,
      phonetic_hint: item.phonetic_hint?.trim() || null
    };
    if (idx >= 0) mockState.config.dictionary[idx] = entry;
    else mockState.config.dictionary.push(entry);
  }
  emitMock('yap://state-changed', cloneState());
  return cloneState();
}

export async function removeDictionaryWord(term: string): Promise<AppStateDto> {
  if (isTauriRuntime()) return invoke<AppStateDto>('remove_dictionary_word', { term });
  mockState.config.dictionary = mockState.config.dictionary.filter((d) => d.term !== term);
  emitMock('yap://state-changed', cloneState());
  return cloneState();
}

export async function setIndianNamesEnabled(enabled: boolean): Promise<AppStateDto> {
  if (isTauriRuntime()) return invoke<AppStateDto>('set_indian_names_enabled', { enabled });
  mockState.config.indian_names_lexicon_enabled = enabled;
  emitMock('yap://state-changed', cloneState());
  return cloneState();
}

export async function addSnippet(
  trigger: string,
  replacement: string,
  matchMode: SnippetMatchMode
): Promise<AppStateDto> {
  if (isTauriRuntime()) {
    return invoke<AppStateDto>('add_snippet', { trigger, replacement, matchMode });
  }
  const cleanTrigger = trigger.trim();
  if (cleanTrigger) {
    const id = cleanTrigger.toLowerCase().replace(/\s+/g, '-');
    mockState.config.snippets = [
      ...mockState.config.snippets.filter((s) => s.trigger.toLowerCase() !== cleanTrigger.toLowerCase()),
      { id, trigger: cleanTrigger, replacement, enabled: true, match_mode: matchMode }
    ];
  }
  emitMock('yap://state-changed', cloneState());
  return cloneState();
}

export async function updateSnippet(
  oldTrigger: string,
  trigger: string,
  replacement: string,
  matchMode: SnippetMatchMode
): Promise<AppStateDto> {
  if (isTauriRuntime()) {
    return invoke<AppStateDto>('update_snippet', { oldTrigger, trigger, replacement, matchMode });
  }
  const cleanTrigger = trigger.trim();
  if (cleanTrigger) {
    mockState.config.snippets = mockState.config.snippets.map((s) =>
      s.trigger === oldTrigger
        ? {
            ...s,
            id: cleanTrigger.toLowerCase().replace(/\s+/g, '-'),
            trigger: cleanTrigger,
            replacement,
            match_mode: matchMode
          }
        : s
    );
  }
  emitMock('yap://state-changed', cloneState());
  return cloneState();
}

export async function importSnippets(entries: ImportSnippetDto[]): Promise<AppStateDto> {
  if (isTauriRuntime()) {
    return invoke<AppStateDto>('import_snippets', { entries });
  }
  for (const item of entries) {
    const cleanTrigger = item.trigger.trim();
    if (!cleanTrigger || !item.replacement.trim()) continue;
    const id = cleanTrigger.toLowerCase().replace(/\s+/g, '-');
    const existing = mockState.config.snippets.find(
      (s) => s.trigger.toLowerCase() === cleanTrigger.toLowerCase()
    );
    const nextItem: VoiceSnippetDto = {
      id,
      trigger: cleanTrigger,
      replacement: item.replacement,
      enabled: existing ? existing.enabled : true,
      match_mode: item.match_mode
    };
    mockState.config.snippets = [
      ...mockState.config.snippets.filter((s) => s.trigger.toLowerCase() !== cleanTrigger.toLowerCase()),
      nextItem
    ];
  }
  emitMock('yap://state-changed', cloneState());
  return cloneState();
}

export async function toggleSnippet(trigger: string, enabled: boolean): Promise<AppStateDto> {
  if (isTauriRuntime()) return invoke<AppStateDto>('toggle_snippet', { trigger, enabled });
  mockState.config.snippets = mockState.config.snippets.map((s) =>
    s.trigger === trigger ? { ...s, enabled } : s
  );
  emitMock('yap://state-changed', cloneState());
  return cloneState();
}

export async function removeSnippet(trigger: string): Promise<AppStateDto> {
  if (isTauriRuntime()) return invoke<AppStateDto>('remove_snippet', { trigger });
  mockState.config.snippets = mockState.config.snippets.filter((s) => s.trigger !== trigger);
  emitMock('yap://state-changed', cloneState());
  return cloneState();
}

export async function searchHistory(query: string, limit = 80): Promise<HistoryEntryDto[]> {
  if (isTauriRuntime()) return invoke<HistoryEntryDto[]>('search_history', { query, limit });
  const q = query.trim().toLowerCase();
  const rows = mockHistory.filter(
    (entry) =>
      !q ||
      entry.text.toLowerCase().includes(q) ||
      (entry.target_app ?? '').toLowerCase().includes(q) ||
      entry.vibe.toLowerCase().includes(q)
  );
  return rows.slice(0, limit);
}

export async function pasteHistoryEntry(id: number): Promise<ActionResultDto> {
  if (isTauriRuntime()) return invoke<ActionResultDto>('paste_history_entry', { id });
  return { ok: true, label: 'Copied for paste' };
}

export async function undoLastDictation(): Promise<ActionResultDto> {
  if (isTauriRuntime()) return invoke<ActionResultDto>('undo_last_dictation');
  return { ok: true, label: 'Undone' };
}

export async function deleteHistoryEntry(id: number): Promise<boolean> {
  if (isTauriRuntime()) return invoke<boolean>('delete_history_entry', { id });
  const before = mockHistory.length;
  mockHistory = mockHistory.filter((h) => h.id !== id);
  mockState.history_count = mockHistory.length;
  return mockHistory.length < before;
}

export async function clearHistory(): Promise<number> {
  if (isTauriRuntime()) return invoke<number>('clear_history');
  const count = mockHistory.length;
  mockHistory = [];
  mockState.history_count = 0;
  return count;
}

export async function setHistoryEnabled(enabled: boolean): Promise<AppStateDto> {
  if (isTauriRuntime()) return invoke<AppStateDto>('set_history_enabled', { enabled });
  mockState.config.history_enabled = enabled;
  emitMock('yap://state-changed', cloneState());
  return cloneState();
}

export async function saveAndTestApiKey(apiKey: string): Promise<ApiKeyTestResultDto> {
  if (isTauriRuntime()) return invoke<ApiKeyTestResultDto>('save_and_test_api_key', { apiKey });
  await new Promise((r) => window.setTimeout(r, 420));
  if (!apiKey.trim()) return { ok: false, message: 'Enter an API key first.' };
  mockState.has_api_key = true;
  emitMock('yap://state-changed', cloneState());
  return { ok: true, message: 'Connected' };
}

export async function testStoredApiKey(): Promise<ApiKeyTestResultDto> {
  if (isTauriRuntime()) return invoke<ApiKeyTestResultDto>('test_stored_api_key');
  await new Promise((r) => window.setTimeout(r, 380));
  return mockState.has_api_key
    ? { ok: true, message: 'Connected' }
    : { ok: false, message: 'No key saved yet.' };
}

export async function deleteApiKey(): Promise<AppStateDto> {
  if (isTauriRuntime()) return invoke<AppStateDto>('delete_api_key');
  mockState.has_api_key = false;
  emitMock('yap://state-changed', cloneState());
  return cloneState();
}

export async function updateAdvancedSettings(
  payload: UpdateAdvancedPayload
): Promise<AppStateDto> {
  if (isTauriRuntime()) return invoke<AppStateDto>('update_advanced_settings', { payload });
  mockState.config.stt_base_url = payload.stt_base_url;
  mockState.config.llm_base_url = payload.llm_base_url;
  mockState.config.llm_model = payload.llm_model;
  mockState.config.llm_fallback_model = payload.llm_fallback_model;
  mockState.config.custom_cleanup_prompt = payload.custom_cleanup_prompt;
  emitMock('yap://state-changed', cloneState());
  return cloneState();
}

export async function updatePowerSettings(payload: UpdatePowerPayload): Promise<AppStateDto> {
  if (isTauriRuntime()) return invoke<AppStateDto>('update_power_settings', { payload });
  if (payload.edit_mode_enabled !== undefined) {
    mockState.config.edit_mode_enabled = payload.edit_mode_enabled;
  }
  if (payload.voice_routing_enabled !== undefined) {
    mockState.config.voice_routing_enabled = payload.voice_routing_enabled;
  }
  if (payload.original_field_insertion_enabled !== undefined) {
    mockState.config.original_field_insertion_enabled = payload.original_field_insertion_enabled;
  }
  if (payload.uia_context_enabled !== undefined) {
    mockState.config.uia_context_enabled = payload.uia_context_enabled;
  }
  emitMock('yap://state-changed', cloneState());
  return cloneState();
}

export async function completeOnboarding(): Promise<void> {
  if (isTauriRuntime()) return invoke<void>('complete_onboarding');
  mockState.config.onboarding_completed = true;
}

export async function openSettings(tab: SettingsTab | null = null): Promise<void> {
  if (isTauriRuntime()) return invoke<void>('open_settings', { tab });
}

export async function openOnboarding(): Promise<void> {
  if (isTauriRuntime()) return invoke<void>('open_onboarding');
}

export async function setDisplayName(name: string | null): Promise<AppStateDto> {
  if (isTauriRuntime()) return invoke<AppStateDto>('set_display_name', { name });
  const cleaned = name?.trim() || null;
  mockState.config.display_name = cleaned;
  mockState.display_name = cleaned ?? 'Saksham';
  emitMock('yap://state-changed', cloneState());
  return cloneState();
}

export async function togglePaused(): Promise<AppStateDto> {
  if (isTauriRuntime()) return invoke<AppStateDto>('toggle_paused');
  mockState.paused = !mockState.paused;
  emitMock('yap://state-changed', cloneState());
  return cloneState();
}

export async function listLocalModels(): Promise<LocalModelStatusDto[]> {
  if (isTauriRuntime()) return invoke<LocalModelStatusDto[]>('list_local_models');
  return [
    {
      id: 'whisper-base-int8',
      name: 'Whisper Base',
      languages_label: 'English, Hindi & Hinglish · Low RAM',
      license: 'MIT',
      approx_size_mb: 165,
      recommended: true,
      installed: false,
      disk_bytes: 0,
      active: mockState.config.local_model_id === 'whisper-base-int8',
      sha256_verified: false
    },
    {
      id: 'whisper-tiny-int8',
      name: 'Whisper Tiny',
      languages_label: 'English, Hindi & Hinglish · Ultra-Light',
      license: 'MIT',
      approx_size_mb: 110,
      recommended: false,
      installed: false,
      disk_bytes: 0,
      active: mockState.config.local_model_id === 'whisper-tiny-int8',
      sha256_verified: false
    },
    {
      id: 'whisper-small-int8',
      name: 'Whisper Small',
      languages_label: 'English, Hindi & Hinglish · Higher Accuracy',
      license: 'MIT',
      approx_size_mb: 265,
      recommended: false,
      installed: false,
      disk_bytes: 0,
      active: mockState.config.local_model_id === 'whisper-small-int8',
      sha256_verified: false
    },
    {
      id: 'parakeet-tdt-0.6b-v3-int8',
      name: 'Parakeet TDT v3',
      languages_label: 'English & European',
      license: 'CC-BY-4.0',
      approx_size_mb: 465,
      recommended: false,
      installed: false,
      disk_bytes: 0,
      active: mockState.config.local_model_id === 'parakeet-tdt-0.6b-v3-int8',
      sha256_verified: false
    },
    {
      id: 'nemotron-3.5-0.6b-560ms-int8',
      name: 'Nemotron 3.5 ASR',
      languages_label: 'English, Hindi & Hinglish (Streaming)',
      license: 'OpenMDW-1.1',
      approx_size_mb: 632,
      recommended: false,
      installed: false,
      disk_bytes: 0,
      active: mockState.config.local_model_id === 'nemotron-3.5-0.6b-560ms-int8',
      sha256_verified: false
    }
  ];
}

export async function downloadLocalModel(modelId: string): Promise<void> {
  if (isTauriRuntime()) return invoke<void>('download_local_model', { modelId });
}

export async function cancelLocalModelDownload(modelId: string): Promise<boolean> {
  if (isTauriRuntime()) return invoke<boolean>('cancel_local_model_download', { modelId });
  return true;
}

export async function deleteLocalModel(modelId: string): Promise<AppStateDto> {
  if (isTauriRuntime()) return invoke<AppStateDto>('delete_local_model', { modelId });
  if (mockState.config.local_model_id === modelId) {
    mockState.config.local_model_id = null;
  }
  emitMock('yap://state-changed', cloneState());
  return cloneState();
}

export async function setEngineMode(
  engine: EngineMode,
  localModelId: string | null = null
): Promise<AppStateDto> {
  if (isTauriRuntime()) {
    return invoke<AppStateDto>('set_engine_mode', { engine, localModelId });
  }
  mockState.config.engine = engine;
  if (localModelId !== null) {
    mockState.config.local_model_id = localModelId || null;
  }
  emitMock('yap://state-changed', cloneState());
  return cloneState();
}

export async function getLocalWorkerStatus(): Promise<LocalWorkerStatusDto> {
  if (isTauriRuntime()) return invoke<LocalWorkerStatusDto>('get_local_worker_status');
  return {
    running: false,
    model_id: mockState.config.local_model_id ?? null,
    idle_timeout_secs: mockState.config.local_idle_timeout_secs ?? 300
  };
}

export async function getHealthStatus(): Promise<HealthReportDto> {
  if (isTauriRuntime()) return invoke<HealthReportDto>('get_health_status');
  return {
    status: mockState.has_api_key ? 'ok' : 'degraded',
    app_name: mockState.app_name,
    version: mockState.version,
    components: [
      { name: 'microphone', status: 'ok', detail: 'Preview mode' },
      {
        name: 'credential_manager',
        status: mockState.has_api_key ? 'ok' : 'degraded',
        detail: mockState.has_api_key ? 'Configured' : 'No API key configured'
      }
    ]
  };
}

export async function getFeatureFlags(): Promise<FeatureFlagsDto> {
  if (isTauriRuntime()) return invoke<FeatureFlagsDto>('get_feature_flags');
  return {
    cloud_proxy: true,
    edit_mode: true,
    voice_routing: true,
    offline_stt: true,
    hinglish_to_english: true,
    uia_context_opt_in: false,
    auto_update_check: true
  };
}

export function presetDisplayLabel(
  preset: HotkeyPreset,
  platform?: 'windows' | 'macos' | 'other'
): string {
  if (platform === 'macos') {
    if (preset === 'right_alt') return 'Right Option';
    if (preset === 'right_ctrl') return 'Right Control';
  }
  return PRESET_DISPLAY[preset];
}

export async function getMacPermissions(): Promise<MacPermissionsDto | null> {
  if (isTauriRuntime()) return invoke<MacPermissionsDto | null>('get_mac_permissions');
  return null;
}

export async function openMacPermissionSettings(
  pane: 'accessibility' | 'input_monitoring' | 'microphone'
): Promise<void> {
  if (isTauriRuntime()) {
    await invoke('open_mac_permission_settings', { pane });
  }
}

export async function checkForUpdates(): Promise<UpdateCheckResultDto> {
  if (isTauriRuntime()) return invoke<UpdateCheckResultDto>('check_for_updates');
  return {
    current_version: mockState.version,
    latest_version: mockState.version,
    update_available: false,
    release_url: null
  };
}

/* =====================================================================
   Event Subscriptions
   ===================================================================== */

export async function onYapEvent<T>(
  eventName:
    | 'yap://state-changed'
    | 'yap://navigate'
    | 'yap://mic-level'
    | 'yap://hotkey-captured'
    | 'yap://model-download-progress',
  handler: (payload: T) => void
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<T>(eventName, (event) => handler(event.payload));
  }
  let set = mockListeners.get(eventName);
  if (!set) {
    set = new Set();
    mockListeners.set(eventName, set);
  }
  const wrapped = (p: unknown) => handler(p as T);
  set.add(wrapped);
  return () => {
    set?.delete(wrapped);
  };
}
