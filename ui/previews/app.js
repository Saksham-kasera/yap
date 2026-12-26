/* Yap — Phase 4 Visual Direction Previews (100% offline, zero fetch/ESM) */
(function () {
  'use strict';

  var html = document.documentElement;

  /* ---------------- Direction Metadata ---------------- */
  var DIRECTION_META = {
    editorial: {
      title: 'ElevenLabs Quiet Editorial',
      desc: 'Warm off-white paper canvas, EB Garamond serif headings, near-black ink pills, faint pastel atmosphere strictly behind the window.'
    },
    paper: {
      title: 'Warm Paper & Forest Pine',
      desc: 'Notype × Wispr Flow: tactile ivory canvas, warm parchment sidebar, 12px bordered SettingsCards, and deep forest pine accents.'
    },
    studio: {
      title: 'Apple Studio Monochrome',
      desc: 'Precision alabaster & deep studio surfaces, pure Inter sans everywhere, monochrome ink pills, semantic dots only for live status.'
    }
  };

  var LANG_DESCRIPTIONS = {
    auto: 'Detects English, Hindi, or Hinglish automatically on every clip.',
    en: 'Keeps transcription strictly in English with crisp punctuation and casing.',
    hi: 'Outputs Hindi in native Devanagari script (हिंदी).',
    hinglish: 'Preserves conversational Hindi-English mixed phrasing in Roman script.',
    'hi-en': 'Translates spoken Hinglish naturally into crisp English while keeping Indian names intact.'
  };

  var ISLAND_LABELS = {
    listening: { label: 'Listening', text: '', chip: '', timer: '0:04' },
    locked: { label: 'Locked (Hands-Free)', text: '', chip: '', timer: '0:19' },
    thinking: { label: 'Thinking', text: 'Cleaning up…', chip: '', timer: '' },
    done: { label: 'Done', text: 'Inserted at cursor', chip: 'Pasted', timer: '' },
    error: { label: 'Error', text: 'Mic disconnected', chip: 'Retry', timer: '' },
    hidden: { label: 'Hidden', text: '', chip: '', timer: '' }
  };

  var VIBE_SAMPLES = [
    {
      raw: 'um so yaar kal morning mein standup ke baad we should like ship the Tauri build and ping Pranav on Discord okay',
      outputs: {
        raw: 'um so yaar kal morning mein standup ke baad we should like ship the Tauri build and ping Pranav on Discord okay',
        clean: 'Tomorrow morning after standup, we should ship the Tauri build and ping Pranav on Discord.',
        casual: 'Tomorrow after standup, let’s ship the Tauri build and ping Pranav on Discord.',
        formal: 'Following tomorrow morning’s standup, let us ship the Tauri build and notify Pranav on Discord.'
      }
    },
    {
      raw: 'hi Aishwarya basically uh proposal PDF revise kar diya hai please check section three aur confirm if Friday three PM works',
      outputs: {
        raw: 'hi Aishwarya basically uh proposal PDF revise kar diya hai please check section three aur confirm if Friday three PM works',
        clean: 'Hi Aishwarya, I have revised the proposal PDF. Please check section three and confirm if Friday at 3 PM works.',
        casual: 'Hey Aishwarya, updated the proposal PDF! Take a look at section 3 and let me know if Friday 3 PM works.',
        formal: 'Dear Aishwarya, I have updated the proposal PDF. Could you please review section three and confirm whether Friday at 3:00 PM works for you?'
      }
    },
    {
      raw: 'note to self uh Bluetooth AirPods connect hone ke baad first word cut off ho raha tha check WASAPI buffer warmup',
      outputs: {
        raw: 'note to self uh Bluetooth AirPods connect hone ke baad first word cut off ho raha tha check WASAPI buffer warmup',
        clean: 'Note to self: after Bluetooth AirPods connect, the first word was getting cut off. Check WASAPI buffer warmup.',
        casual: 'Note: first word gets clipped on AirPods over Bluetooth — check WASAPI warmup.',
        formal: 'Action item: investigate first-word clipping over Bluetooth AirPods by verifying the WASAPI buffer warmup window.'
      }
    }
  ];

  /* ---------------- Initial Interactive State ---------------- */
  var state = {
    dir: 'editorial',
    view: 'settings',
    theme: window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light',
    mica: true,
    tab: 'talk',
    overlayStyle: 'island',
    islandState: 'listening',
    talkKey: 'Right Ctrl',
    capturingKey: null, // 'talk' | 'onboarding' | null
    vibe: 'clean',
    sampleIndex: 0,
    onboardStep: 1,
    talkMicTesting: false,
    onboardMicActive: true,
    keyPresent: true,
    rules: [
      { id: 1, app: 'VS Code', vibe: 'Raw' },
      { id: 2, app: 'WhatsApp', vibe: 'Casual' },
      { id: 3, app: 'Chrome / Gmail', vibe: 'Formal' }
    ],
    words: ['HushFlow', 'Tauri', 'WebView2', 'Kaser'],
    snippets: [
      { id: 1, trigger: 'my email', expansion: 'kaser@example.com' },
      { id: 2, trigger: 'github', expansion: 'github.com/kaser-dev' }
    ],
    history: [
      {
        id: 101,
        time: '2 min ago',
        app: 'Chrome / Gmail',
        vibe: 'Formal',
        lang: 'Hinglish → English',
        text: 'Dear Subramanian, I have updated the Phase 4 preview build and pushed the latest notes. Please let me know which visual direction feels right.'
      },
      {
        id: 102,
        time: '14 min ago',
        app: 'WhatsApp',
        vibe: 'Casual',
        lang: 'Hinglish → English',
        text: 'Reach in 10 minutes, stuck slightly near Indiranagar signal.'
      },
      {
        id: 103,
        time: '41 min ago',
        app: 'VS Code',
        vibe: 'Raw',
        lang: 'English',
        text: 'TODO verify WS_EX_NOACTIVATE keeps focus in Notepad and Chrome during Dynamic Island fade out'
      },
      {
        id: 104,
        time: 'Today, 11:08 AM',
        app: 'Discord',
        vibe: 'Clean',
        lang: 'Hinglish → English',
        text: 'Just tested the 32,847-name Indian lexicon — Aishwarya and Pranav came through spelled cleanly with zero extra idle RAM.'
      },
      {
        id: 105,
        time: 'Yesterday, 6:42 PM',
        app: 'Notepad',
        vibe: 'Clean',
        lang: 'English',
        text: 'Keep API keys exclusively in Windows Credential Manager and destroy the WebView2 window on close.'
      }
    ],
    deletedHistoryItem: null,
    deletedAllHistoryBackup: null
  };

  var toastTimer = null;
  var meterTimer = null;
  var dictateTimers = [];
  var islandTimerTick = null;
  var islandSeconds = 4;

  /* ---------------- Utilities ---------------- */
  function $(id) {
    return document.getElementById(id);
  }

  function showToast(message) {
    var toast = $('toast');
    if (!toast) return;
    toast.textContent = message;
    toast.hidden = false;
    toast.classList.add('is-visible');
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(function () {
      toast.classList.remove('is-visible');
      setTimeout(function () {
        if (!toast.classList.contains('is-visible')) {
          toast.hidden = true;
        }
      }, 220);
    }, 2400);
  }

  function formatKeyLabel(evt) {
    if (evt.code === 'ControlRight') return 'Right Ctrl';
    if (evt.code === 'ControlLeft') return 'Left Ctrl';
    if (evt.code === 'AltRight') return 'Right Alt';
    if (evt.code === 'AltLeft') return 'Left Alt';
    if (evt.code === 'ShiftRight') return 'Right Shift';
    if (evt.code === 'ShiftLeft') return 'Left Shift';
    if (evt.code === 'MetaRight') return 'Right Win';
    if (evt.code === 'MetaLeft') return 'Left Win';
    if (evt.code === 'Space') return 'Space';
    if (evt.code === 'CapsLock') return 'Caps Lock';
    if (/^F\d+$/.test(evt.code)) return evt.code;
    if (evt.key && evt.key.length === 1) return evt.key.toUpperCase();
    return evt.code || evt.key;
  }

  function makeIconBtn(title, ariaLabel, pathMarkup, extraClass) {
    var btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'icon-action-btn' + (extraClass ? ' ' + extraClass : '');
    btn.title = title;
    btn.setAttribute('aria-label', ariaLabel);
    btn.innerHTML =
      '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' +
      pathMarkup +
      '</svg>';
    return btn;
  }

  /* ---------------- Theme / Direction / View / Mica ---------------- */
  function applyDirection(dir) {
    state.dir = dir;
    html.setAttribute('data-dir', dir);
    var meta = DIRECTION_META[dir];
    if (meta) {
      $('dir-meta-title').textContent = meta.title;
      $('dir-meta-desc').textContent = meta.desc;
    }
    var btns = document.querySelectorAll('[data-set-dir]');
    for (var i = 0; i < btns.length; i++) {
      var active = btns[i].getAttribute('data-set-dir') === dir;
      btns[i].classList.toggle('is-active', active);
      btns[i].setAttribute('aria-pressed', active ? 'true' : 'false');
    }
  }

  function applyTheme(theme) {
    state.theme = theme;
    html.setAttribute('data-theme', theme);
    var isDark = theme === 'dark';
    var toolbarBtn = $('toolbar-theme-btn');
    var sidebarBtn = $('sidebar-theme-btn');
    toolbarBtn.setAttribute('aria-pressed', isDark ? 'true' : 'false');
    sidebarBtn.setAttribute('aria-pressed', isDark ? 'true' : 'false');
    sidebarBtn.classList.toggle('is-dark', isDark);
    $('toolbar-theme-label').textContent = isDark ? 'Dark' : 'Light';
    $('sidebar-theme-label').textContent = isDark ? 'Dark mode' : 'Light mode';
  }

  function applyMica(on) {
    state.mica = on;
    html.setAttribute('data-mica', on ? 'on' : 'off');
    var btn = $('toolbar-mica-btn');
    btn.classList.toggle('is-active', on);
    btn.setAttribute('aria-pressed', on ? 'true' : 'false');
  }

  function applyView(view) {
    state.view = view;
    html.setAttribute('data-view', view);
    var viewBtns = document.querySelectorAll('[data-set-view]');
    for (var i = 0; i < viewBtns.length; i++) {
      var active = viewBtns[i].getAttribute('data-set-view') === view;
      viewBtns[i].classList.toggle('is-active', active);
      viewBtns[i].setAttribute('aria-pressed', active ? 'true' : 'false');
    }
    var sections = ['settings', 'onboarding', 'island'];
    for (var j = 0; j < sections.length; j++) {
      var el = $('view-' + sections[j]);
      var show = sections[j] === view;
      el.hidden = !show;
      el.classList.toggle('is-active', show);
    }
  }

  function applyTab(tabName, focusTab) {
    state.tab = tabName;
    var tabs = document.querySelectorAll('.sidebar-nav [role="tab"]');
    for (var i = 0; i < tabs.length; i++) {
      var active = tabs[i].getAttribute('data-tab') === tabName;
      tabs[i].classList.toggle('is-active', active);
      tabs[i].setAttribute('aria-selected', active ? 'true' : 'false');
      tabs[i].tabIndex = active ? 0 : -1;
      if (active && focusTab) tabs[i].focus();
    }
    var panels = document.querySelectorAll('#view-settings [role="tabpanel"]');
    for (var j = 0; j < panels.length; j++) {
      var show = panels[j].id === 'panel-' + tabName;
      panels[j].hidden = !show;
      panels[j].classList.toggle('is-active', show);
    }
  }

  /* ---------------- Dynamic Island Control ---------------- */
  function setIslandState(islandState) {
    state.islandState = islandState;
    var island = $('stage-island');
    var info = ISLAND_LABELS[islandState] || ISLAND_LABELS.listening;
    island.setAttribute('data-island-state', islandState);
    island.setAttribute('data-overlay-style', state.overlayStyle);
    $('stage-island-text').textContent = info.text;
    $('stage-island-chip').textContent = info.chip;
    $('stage-island-chip').className = 'island-chip' + (islandState === 'error' ? ' island-chip-error' : '');
    if (info.timer) {
      $('stage-island-timer').textContent = info.timer;
    }
    $('stage-island-state-label').textContent = info.label;

    var pills = document.querySelectorAll('#island-state-pills [data-set-island]');
    for (var i = 0; i < pills.length; i++) {
      var active = pills[i].getAttribute('data-set-island') === islandState;
      pills[i].classList.toggle('is-active', active);
      pills[i].setAttribute('aria-pressed', active ? 'true' : 'false');
    }

    var cells = document.querySelectorAll('#island-gallery-grid .gallery-cell');
    for (var j = 0; j < cells.length; j++) {
      cells[j].classList.toggle('is-selected', cells[j].getAttribute('data-set-island') === islandState);
    }

    if (islandTimerTick) {
      clearInterval(islandTimerTick);
      islandTimerTick = null;
    }
    if (islandState === 'listening' || islandState === 'locked') {
      islandSeconds = islandState === 'locked' ? 19 : 4;
      islandTimerTick = setInterval(function () {
        if (window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;
        islandSeconds += 1;
        var mins = Math.floor(islandSeconds / 60);
        var secs = islandSeconds % 60;
        $('stage-island-timer').textContent = mins + ':' + (secs < 10 ? '0' : '') + secs;
      }, 1000);
    }
  }

  function applyOverlayStyle(style) {
    state.overlayStyle = style;
    $('stage-island').setAttribute('data-overlay-style', style);
    var caption = $('stage-island-caption').firstElementChild;
    caption.textContent = style === 'pill' ? 'Bottom Pill (Compact)' : 'Apple Dynamic Island (Top)';
    var btns = document.querySelectorAll('#overlay-style-selector [data-overlay]');
    for (var i = 0; i < btns.length; i++) {
      var selected = btns[i].getAttribute('data-overlay') === style;
      btns[i].classList.toggle('is-selected', selected);
      btns[i].setAttribute('aria-checked', selected ? 'true' : 'false');
    }
  }

  /* ---------------- Mic Level Meters ---------------- */
  function buildMeterBars(containerId, count) {
    var container = $(containerId);
    if (!container) return;
    container.innerHTML = '';
    for (var i = 0; i < count; i++) {
      var bar = document.createElement('span');
      bar.className = 'meter-bar';
      bar.style.height = '18%';
      container.appendChild(bar);
    }
  }

  function animateMeter(containerId, active, intensity) {
    var container = $(containerId);
    if (!container) return;
    var bars = container.children;
    for (var i = 0; i < bars.length; i++) {
      if (!active) {
        bars[i].style.height = '16%';
        bars[i].classList.remove('is-lit');
      } else {
        var wave = Math.sin((Date.now() / 160) + i * 0.65) * 0.5 + 0.5;
        var rand = Math.random() * 0.55;
        var pct = Math.max(16, Math.min(98, Math.round((wave * 0.55 + rand) * intensity)));
        bars[i].style.height = pct + '%';
        bars[i].classList.toggle('is-lit', pct > 28);
      }
    }
  }

  function startMeterLoop() {
    if (meterTimer) clearInterval(meterTimer);
    meterTimer = setInterval(function () {
      var reduced = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
      animateMeter('talk-meter-bars', state.talkMicTesting && !reduced, 92);
      animateMeter('onboard-meter-bars', state.onboardMicActive && state.view === 'onboarding' && state.onboardStep === 1 && !reduced, 88);
    }, 110);
  }

  /* ---------------- Vibe Live Preview & Rules ---------------- */
  function renderVibePreview() {
    var sample = VIBE_SAMPLES[state.sampleIndex] || VIBE_SAMPLES[0];
    var labelMap = { raw: 'Raw', clean: 'Clean', casual: 'Casual', formal: 'Formal' };
    $('vibe-before-text').textContent = sample.raw;
    $('vibe-after-text').textContent = sample.outputs[state.vibe] || sample.outputs.clean;
    $('vibe-after-badge').textContent = labelMap[state.vibe] || 'Clean';

    var cards = document.querySelectorAll('#vibe-grid .vibe-card');
    for (var i = 0; i < cards.length; i++) {
      var selected = cards[i].getAttribute('data-vibe') === state.vibe;
      cards[i].classList.toggle('is-selected', selected);
      cards[i].setAttribute('aria-checked', selected ? 'true' : 'false');
    }

    var sampleBtns = document.querySelectorAll('[data-sample]');
    for (var j = 0; j < sampleBtns.length; j++) {
      sampleBtns[j].classList.toggle('is-active', Number(sampleBtns[j].getAttribute('data-sample')) === state.sampleIndex);
    }
  }

  function renderRules() {
    var list = $('rules-list');
    list.innerHTML = '';
    if (state.rules.length === 0) {
      var empty = document.createElement('div');
      empty.className = 'empty-row';
      empty.textContent = 'No per-app overrides yet. All apps use your default vibe.';
      list.appendChild(empty);
      return;
    }
    state.rules.forEach(function (rule) {
      var row = document.createElement('div');
      row.className = 'settings-row compact-row';

      var left = document.createElement('div');
      left.className = 'rule-app-name';
      var title = document.createElement('span');
      title.className = 'row-title';
      title.textContent = rule.app;
      left.appendChild(title);

      var right = document.createElement('div');
      right.className = 'row-control row-control-inline';
      var badge = document.createElement('span');
      badge.className = 'soft-badge';
      badge.textContent = rule.vibe;
      right.appendChild(badge);

      var del = makeIconBtn(
        'Remove rule',
        'Remove rule for ' + rule.app,
        '<path d="M4 7h16"></path><path d="M9 7V5a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2"></path><path d="M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12"></path>',
        'is-danger'
      );
      del.addEventListener('click', function () {
        state.rules = state.rules.filter(function (r) { return r.id !== rule.id; });
        renderRules();
        showToast('Removed rule for ' + rule.app);
      });
      right.appendChild(del);

      row.appendChild(left);
      row.appendChild(right);
      list.appendChild(row);
    });
  }

  /* ---------------- Words & Snippets ---------------- */
  function renderWords() {
    var list = $('dict-chip-list');
    list.innerHTML = '';
    if (state.words.length === 0) {
      var empty = document.createElement('span');
      empty.className = 'row-desc';
      empty.textContent = 'No personal dictionary words yet.';
      list.appendChild(empty);
      return;
    }
    state.words.forEach(function (word) {
      var chip = document.createElement('span');
      chip.className = 'word-chip';
      var txt = document.createElement('span');
      txt.textContent = word;
      chip.appendChild(txt);

      var remove = document.createElement('button');
      remove.type = 'button';
      remove.className = 'word-chip-remove';
      remove.setAttribute('aria-label', 'Remove ' + word);
      remove.textContent = '×';
      remove.addEventListener('click', function () {
        state.words = state.words.filter(function (w) { return w !== word; });
        renderWords();
      });
      chip.appendChild(remove);
      list.appendChild(chip);
    });
  }

  function renderSnippets() {
    var list = $('snippets-list');
    list.innerHTML = '';
    if (state.snippets.length === 0) {
      var empty = document.createElement('div');
      empty.className = 'empty-row';
      empty.textContent = 'No voice snippets yet.';
      list.appendChild(empty);
      return;
    }
    state.snippets.forEach(function (sn) {
      var row = document.createElement('div');
      row.className = 'settings-row compact-row';

      var info = document.createElement('div');
      info.className = 'snippet-pair';
      var trigger = document.createElement('span');
      trigger.className = 'snippet-trigger';
      trigger.textContent = '“' + sn.trigger + '”';
      var arrow = document.createElement('span');
      arrow.className = 'snippet-arrow';
      arrow.setAttribute('aria-hidden', 'true');
      arrow.textContent = '→';
      var exp = document.createElement('code');
      exp.className = 'snippet-expansion';
      exp.textContent = sn.expansion;
      info.appendChild(trigger);
      info.appendChild(arrow);
      info.appendChild(exp);

      var del = makeIconBtn(
        'Remove snippet',
        'Remove snippet ' + sn.trigger,
        '<path d="M4 7h16"></path><path d="M9 7V5a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2"></path><path d="M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12"></path>',
        'is-danger'
      );
      del.addEventListener('click', function () {
        state.snippets = state.snippets.filter(function (s) { return s.id !== sn.id; });
        renderSnippets();
        showToast('Removed snippet “' + sn.trigger + '”');
      });

      row.appendChild(info);
      row.appendChild(del);
      list.appendChild(row);
    });
  }

  /* ---------------- History ---------------- */
  function renderHistory() {
    var list = $('history-list');
    var query = ($('history-search-input').value || '').trim().toLowerCase();
    var undoBtn = $('history-undo-btn');
    undoBtn.hidden = !state.deletedHistoryItem && !state.deletedAllHistoryBackup;
    undoBtn.textContent = state.deletedAllHistoryBackup ? 'Undo clear' : 'Undo delete';

    var filtered = state.history.filter(function (item) {
      if (!query) return true;
      return (
        item.text.toLowerCase().indexOf(query) !== -1 ||
        item.app.toLowerCase().indexOf(query) !== -1 ||
        item.vibe.toLowerCase().indexOf(query) !== -1
      );
    });

    list.innerHTML = '';
    if (filtered.length === 0) {
      var empty = document.createElement('div');
      empty.className = 'empty-row';
      empty.textContent = query ? 'No matching transcripts found.' : 'History is empty. New dictations will appear here.';
      list.appendChild(empty);
      return;
    }

    filtered.forEach(function (item) {
      var row = document.createElement('article');
      row.className = 'history-item';

      var body = document.createElement('div');
      body.className = 'history-body';

      var meta = document.createElement('div');
      meta.className = 'history-meta';
      var appSpan = document.createElement('strong');
      appSpan.textContent = item.app;
      var vibeBadge = document.createElement('span');
      vibeBadge.className = 'soft-badge';
      vibeBadge.textContent = item.vibe;
      var timeSpan = document.createElement('span');
      timeSpan.className = 'history-time';
      timeSpan.textContent = item.time + ' · ' + item.lang;
      meta.appendChild(appSpan);
      meta.appendChild(vibeBadge);
      meta.appendChild(timeSpan);

      var textP = document.createElement('p');
      textP.className = 'history-text';
      textP.textContent = item.text;

      body.appendChild(meta);
      body.appendChild(textP);

      var actions = document.createElement('div');
      actions.className = 'history-actions';

      var pasteBtn = document.createElement('button');
      pasteBtn.type = 'button';
      pasteBtn.className = 'btn-secondary btn-sm';
      pasteBtn.textContent = 'Paste Again';
      pasteBtn.addEventListener('click', function () {
        showToast('Pasted into active app (simulated)');
      });

      var delBtn = document.createElement('button');
      delBtn.type = 'button';
      delBtn.className = 'btn-danger-ghost btn-sm';
      delBtn.textContent = 'Delete';
      delBtn.addEventListener('click', function () {
        var idx = state.history.findIndex(function (h) { return h.id === item.id; });
        state.deletedHistoryItem = { item: item, index: idx };
        state.deletedAllHistoryBackup = null;
        state.history = state.history.filter(function (h) { return h.id !== item.id; });
        renderHistory();
        showToast('Deleted transcript — click Undo to restore');
      });

      actions.appendChild(pasteBtn);
      actions.appendChild(delBtn);

      row.appendChild(body);
      row.appendChild(actions);
      list.appendChild(row);
    });
  }

  /* ---------------- Onboarding ---------------- */
  function applyOnboardStep(step) {
    state.onboardStep = Math.max(1, Math.min(3, step));
    var screens = document.querySelectorAll('.onboard-screen');
    for (var i = 0; i < screens.length; i++) {
      var s = Number(screens[i].getAttribute('data-step'));
      var active = s === state.onboardStep;
      screens[i].hidden = !active;
      screens[i].classList.toggle('is-active', active);
    }

    var indicators = document.querySelectorAll('[data-step-indicator]');
    for (var j = 0; j < indicators.length; j++) {
      var num = Number(indicators[j].getAttribute('data-step-indicator'));
      indicators[j].classList.toggle('is-current', num === state.onboardStep);
      indicators[j].classList.toggle('is-done', num < state.onboardStep);
    }

    $('onboard-step-counter').textContent = state.onboardStep + ' / 3';
    $('onboard-back-btn').disabled = state.onboardStep === 1;
    $('onboard-next-btn').textContent = state.onboardStep === 3 ? 'Finish Setup' : 'Next';
  }

  function clearDictationSimulation() {
    dictateTimers.forEach(function (t) { clearTimeout(t); });
    dictateTimers = [];
  }

  function runFirstSentenceSimulation() {
    clearDictationSimulation();
    var out = $('first-sentence-output');
    var btn = $('simulate-dictate-btn');
    var label = $('simulate-dictate-label');
    btn.disabled = true;
    label.textContent = 'Listening…';
    out.innerHTML = '<span class="sentence-live-hint">Speaking: “uh kal subah review ke baad please send the updated build to Pranav”</span>';
    setIslandState('listening');

    dictateTimers.push(setTimeout(function () {
      label.textContent = 'Cleaning up…';
      setIslandState('thinking');
    }, 1500));

    dictateTimers.push(setTimeout(function () {
      setIslandState('done');
      var sentence = 'Tomorrow morning after the review, please send the updated build to Pranav.';
      var idx = 0;
      out.textContent = '';
      var reduced = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
      if (reduced) {
        out.textContent = sentence;
        label.textContent = 'Try again';
        btn.disabled = false;
        showToast('Pasted cleanly with Dynamic Island');
        return;
      }
      var typer = setInterval(function () {
        idx += 2;
        out.textContent = sentence.slice(0, idx);
        if (idx >= sentence.length) {
          clearInterval(typer);
          label.textContent = 'Try again';
          btn.disabled = false;
          showToast('Pasted cleanly with Dynamic Island');
        }
      }, 28);
      dictateTimers.push(typer);
    }, 2700));
  }

  /* ---------------- Key Capture ---------------- */
  function stopKeyCapture(cancelMsg) {
    state.capturingKey = null;
    $('talk-key-badge').classList.remove('is-capturing');
    $('talk-key-badge').textContent = state.talkKey;
    $('record-key-btn').textContent = 'Record Key';
    $('onboard-key-pad').classList.remove('is-capturing');
    $('onboard-key-label').textContent = state.talkKey;
    $('onboard-key-hint').textContent = 'Click here, then press any key to reassign';
    if (cancelMsg) showToast(cancelMsg);
  }

  /* ---------------- Privacy Key Area ---------------- */
  function renderKeyState() {
    $('key-present-row').hidden = !state.keyPresent;
    $('key-missing-row').hidden = state.keyPresent;
    $('key-storage-badge').textContent = state.keyPresent ? 'Windows Credential Manager' : 'Not configured';
  }

  /* ---------------- Wire Event Listeners ---------------- */
  function initEvents() {
    // Direction switcher
    document.querySelectorAll('[data-set-dir]').forEach(function (btn) {
      btn.addEventListener('click', function () {
        applyDirection(btn.getAttribute('data-set-dir'));
      });
    });

    // View switcher
    document.querySelectorAll('[data-set-view]').forEach(function (btn) {
      btn.addEventListener('click', function () {
        applyView(btn.getAttribute('data-set-view'));
      });
    });

    // Theme toggles (toolbar + sidebar stay synced)
    $('toolbar-theme-btn').addEventListener('click', function () {
      applyTheme(state.theme === 'light' ? 'dark' : 'light');
    });
    $('sidebar-theme-btn').addEventListener('click', function () {
      applyTheme(state.theme === 'light' ? 'dark' : 'light');
    });

    // Mica toggle
    $('toolbar-mica-btn').addEventListener('click', function () {
      applyMica(!state.mica);
    });

    // Settings sidebar tabs + arrow key navigation
    var tabButtons = Array.prototype.slice.call(document.querySelectorAll('.sidebar-nav [role="tab"]'));
    tabButtons.forEach(function (btn, idx) {
      btn.addEventListener('click', function () {
        applyTab(btn.getAttribute('data-tab'), false);
      });
      btn.addEventListener('keydown', function (evt) {
        if (evt.key === 'ArrowDown' || evt.key === 'ArrowRight') {
          evt.preventDefault();
          var next = tabButtons[(idx + 1) % tabButtons.length];
          applyTab(next.getAttribute('data-tab'), true);
        } else if (evt.key === 'ArrowUp' || evt.key === 'ArrowLeft') {
          evt.preventDefault();
          var prev = tabButtons[(idx - 1 + tabButtons.length) % tabButtons.length];
          applyTab(prev.getAttribute('data-tab'), true);
        }
      });
    });

    // Talk: Test Mic toggle
    $('talk-mic-test-btn').addEventListener('click', function () {
      state.talkMicTesting = !state.talkMicTesting;
      var btn = $('talk-mic-test-btn');
      btn.setAttribute('aria-pressed', state.talkMicTesting ? 'true' : 'false');
      btn.textContent = state.talkMicTesting ? 'Stop Test' : 'Test Mic';
      $('talk-mic-status').textContent = state.talkMicTesting ? 'Listening to live input (simulated)…' : 'Ready to test';
    });

    // Talk: Record Key
    $('record-key-btn').addEventListener('click', function () {
      if (state.capturingKey === 'talk') {
        stopKeyCapture('Key capture cancelled');
        return;
      }
      state.capturingKey = 'talk';
      $('talk-key-badge').textContent = 'Press any key…';
      $('talk-key-badge').classList.add('is-capturing');
      $('record-key-btn').textContent = 'Cancel';
    });

    // Talk: Language segmented control
    document.querySelectorAll('#lang-selector [data-lang]').forEach(function (btn) {
      btn.addEventListener('click', function () {
        var lang = btn.getAttribute('data-lang');
        document.querySelectorAll('#lang-selector [data-lang]').forEach(function (b) {
          var selected = b === btn;
          b.classList.toggle('is-selected', selected);
          b.setAttribute('aria-checked', selected ? 'true' : 'false');
        });
        $('lang-description').textContent = LANG_DESCRIPTIONS[lang] || '';
      });
    });

    // Talk: Overlay style
    document.querySelectorAll('#overlay-style-selector [data-overlay]').forEach(function (btn) {
      btn.addEventListener('click', function () {
        applyOverlayStyle(btn.getAttribute('data-overlay'));
        showToast(btn.getAttribute('data-overlay') === 'pill' ? 'Overlay set to Bottom Pill' : 'Overlay set to Apple Dynamic Island');
      });
    });

    // Talk: Speech model
    document.querySelectorAll('#model-selector [data-model]').forEach(function (btn) {
      btn.addEventListener('click', function () {
        document.querySelectorAll('#model-selector [data-model]').forEach(function (b) {
          var selected = b === btn;
          b.classList.toggle('is-selected', selected);
          b.setAttribute('aria-checked', selected ? 'true' : 'false');
        });
      });
    });

    // Vibe cards & sample switcher
    document.querySelectorAll('#vibe-grid .vibe-card').forEach(function (card) {
      card.addEventListener('click', function () {
        state.vibe = card.getAttribute('data-vibe');
        renderVibePreview();
      });
    });
    document.querySelectorAll('[data-sample]').forEach(function (btn) {
      btn.addEventListener('click', function () {
        state.sampleIndex = Number(btn.getAttribute('data-sample'));
        renderVibePreview();
      });
    });

    // Per-app rules add form
    $('toggle-add-rule-btn').addEventListener('click', function () {
      var form = $('add-rule-form');
      form.hidden = !form.hidden;
      if (!form.hidden) $('rule-app-input').focus();
    });
    $('cancel-add-rule-btn').addEventListener('click', function () {
      $('add-rule-form').hidden = true;
    });
    $('add-rule-form').addEventListener('submit', function (evt) {
      evt.preventDefault();
      var app = $('rule-app-input').value.trim();
      var vibe = $('rule-vibe-select').value;
      if (!app) return;
      state.rules.push({ id: Date.now(), app: app, vibe: vibe });
      $('rule-app-input').value = '';
      $('add-rule-form').hidden = true;
      renderRules();
      showToast('Added rule: ' + app + ' → ' + vibe);
    });

    // Words dictionary
    $('dict-add-form').addEventListener('submit', function (evt) {
      evt.preventDefault();
      var word = $('dict-word-input').value.trim();
      if (!word) return;
      if (state.words.indexOf(word) === -1) {
        state.words.push(word);
        renderWords();
        showToast('Added “' + word + '” to dictionary');
      }
      $('dict-word-input').value = '';
    });

    // Indian names lexicon switch
    $('lexicon-toggle').addEventListener('click', function () {
      var on = this.getAttribute('aria-checked') !== 'true';
      this.setAttribute('aria-checked', on ? 'true' : 'false');
      this.classList.toggle('is-on', on);
      showToast(on ? 'Indian Names Lexicon enabled' : 'Indian Names Lexicon paused');
    });

    // Voice snippets add form
    $('toggle-add-snippet-btn').addEventListener('click', function () {
      var form = $('add-snippet-form');
      form.hidden = !form.hidden;
      if (!form.hidden) $('snippet-trigger-input').focus();
    });
    $('cancel-add-snippet-btn').addEventListener('click', function () {
      $('add-snippet-form').hidden = true;
    });
    $('add-snippet-form').addEventListener('submit', function (evt) {
      evt.preventDefault();
      var trigger = $('snippet-trigger-input').value.trim();
      var expansion = $('snippet-expansion-input').value.trim();
      if (!trigger || !expansion) return;
      state.snippets.push({ id: Date.now(), trigger: trigger, expansion: expansion });
      $('snippet-trigger-input').value = '';
      $('snippet-expansion-input').value = '';
      $('add-snippet-form').hidden = true;
      renderSnippets();
      showToast('Saved snippet “' + trigger + '”');
    });

    // History search + undo
    $('history-search-input').addEventListener('input', renderHistory);
    $('history-undo-btn').addEventListener('click', function () {
      if (state.deletedAllHistoryBackup) {
        state.history = state.deletedAllHistoryBackup.slice();
        state.deletedAllHistoryBackup = null;
        renderHistory();
        showToast('History restored');
      } else if (state.deletedHistoryItem) {
        var entry = state.deletedHistoryItem;
        state.history.splice(Math.max(0, entry.index), 0, entry.item);
        state.deletedHistoryItem = null;
        renderHistory();
        showToast('Transcript restored');
      }
    });

    // Privacy API key test / delete / re-save
    $('privacy-test-key-btn').addEventListener('click', function () {
      var status = $('privacy-conn-status');
      status.className = 'conn-status';
      status.textContent = 'Checking…';
      setTimeout(function () {
        status.className = 'conn-status is-ok';
        status.textContent = '✓ Connected · 142 ms latency';
      }, 450);
    });
    $('privacy-delete-key-btn').addEventListener('click', function () {
      state.keyPresent = false;
      $('privacy-conn-status').textContent = '';
      renderKeyState();
      showToast('API key removed from Windows Credential Manager');
    });
    $('privacy-save-key-btn').addEventListener('click', function () {
      var val = $('privacy-new-key-input').value.trim();
      if (!val) {
        showToast('Enter a key first');
        return;
      }
      state.keyPresent = true;
      $('privacy-new-key-input').value = '';
      renderKeyState();
      showToast('Saved to Windows Credential Manager');
    });

    // Privacy Save Local History + Clear All
    $('save-history-toggle').addEventListener('click', function () {
      var on = this.getAttribute('aria-checked') !== 'true';
      this.setAttribute('aria-checked', on ? 'true' : 'false');
      this.classList.toggle('is-on', on);
      showToast(on ? 'Local text history enabled' : 'Local text history paused');
    });
    $('clear-all-history-btn').addEventListener('click', function () {
      if (state.history.length === 0) {
        showToast('History is already empty');
        return;
      }
      state.deletedAllHistoryBackup = state.history.slice();
      state.deletedHistoryItem = null;
      state.history = [];
      renderHistory();
      showToast('All local history cleared — undo available in History');
    });

    // Advanced Settings Accordion (collapsed by default)
    $('advanced-accordion-btn').addEventListener('click', function () {
      var expanded = this.getAttribute('aria-expanded') === 'true';
      this.setAttribute('aria-expanded', expanded ? 'false' : 'true');
      $('advanced-panel').hidden = expanded;
    });

    // Onboarding navigation & controls
    $('onboard-back-btn').addEventListener('click', function () {
      applyOnboardStep(state.onboardStep - 1);
    });
    $('onboard-next-btn').addEventListener('click', function () {
      if (state.onboardStep < 3) {
        applyOnboardStep(state.onboardStep + 1);
      } else {
        showToast('Setup complete — opening Settings');
        applyView('settings');
      }
    });
    $('onboard-mic-toggle').addEventListener('click', function () {
      state.onboardMicActive = !state.onboardMicActive;
      this.setAttribute('aria-pressed', state.onboardMicActive ? 'true' : 'false');
      this.textContent = state.onboardMicActive ? 'Pause test' : 'Resume test';
    });
    $('onboard-key-pad').addEventListener('click', function () {
      if (state.capturingKey === 'onboarding') {
        stopKeyCapture('Key capture cancelled');
        return;
      }
      state.capturingKey = 'onboarding';
      this.classList.add('is-capturing');
      $('onboard-key-label').textContent = 'Press a key…';
      $('onboard-key-hint').textContent = 'Esc cancels without changing';
    });
    document.querySelectorAll('#onboard-mode-switch [data-engine]').forEach(function (btn) {
      btn.addEventListener('click', function () {
        var engine = btn.getAttribute('data-engine');
        document.querySelectorAll('#onboard-mode-switch [data-engine]').forEach(function (b) {
          var selected = b === btn;
          b.classList.toggle('is-selected', selected);
          b.setAttribute('aria-checked', selected ? 'true' : 'false');
        });
        $('onboard-cloud-panel').hidden = engine !== 'cloud';
        $('onboard-offline-panel').hidden = engine !== 'offline';
      });
    });
    $('onboard-test-key-btn').addEventListener('click', function () {
      var st = $('onboard-conn-status');
      st.className = 'conn-status';
      st.textContent = 'Testing connection…';
      setTimeout(function () {
        st.className = 'conn-status is-ok';
        st.textContent = '✓ Connected to Groq · Ready to dictate';
      }, 400);
    });
    $('simulate-dictate-btn').addEventListener('click', runFirstSentenceSimulation);

    // Dynamic Island state pills & gallery cards
    document.querySelectorAll('[data-set-island]').forEach(function (btn) {
      btn.addEventListener('click', function () {
        setIslandState(btn.getAttribute('data-set-island'));
      });
    });

    // Global keyboard shortcuts (1/2/3 switch directions; Esc cancels key capture)
    document.addEventListener('keydown', function (evt) {
      if (state.capturingKey) {
        evt.preventDefault();
        if (evt.key === 'Escape') {
          stopKeyCapture('Kept ' + state.talkKey);
          return;
        }
        state.talkKey = formatKeyLabel(evt);
        stopKeyCapture('Talk key set to ' + state.talkKey);
        return;
      }

      var tag = (evt.target && evt.target.tagName) || '';
      if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || evt.metaKey || evt.ctrlKey || evt.altKey) {
        return;
      }
      if (evt.key === '1') applyDirection('editorial');
      if (evt.key === '2') applyDirection('paper');
      if (evt.key === '3') applyDirection('studio');
    });
  }

  /* ---------------- Boot ---------------- */
  buildMeterBars('talk-meter-bars', 32);
  buildMeterBars('onboard-meter-bars', 36);
  applyDirection(state.dir);
  applyTheme(state.theme);
  applyMica(state.mica);
  applyView(state.view);
  applyTab(state.tab, false);
  setIslandState('listening');
  renderVibePreview();
  renderRules();
  renderWords();
  renderSnippets();
  renderHistory();
  renderKeyState();
  applyOnboardStep(1);
  initEvents();
  startMeterLoop();
})();
