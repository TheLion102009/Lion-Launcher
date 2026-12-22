/**
 * MC Utilities – Sounds & Notenblöcke. Abgespielt wird nativ im Backend (rodio), nicht im
 * Webview: WebKitGTK stürzt bei Web Audio ab, wenn GStreamer-Plugins fehlen.
 */

let mcuSoundEventsPromise = null;

function mcuLoadSoundEvents() {
    if (!mcuSoundEventsPromise) {
        mcuSoundEventsPromise = invoke('mcutils_sound_events', { language: mcuGameLanguage() });
        mcuSoundEventsPromise.catch(() => { mcuSoundEventsPromise = null; });
    }
    return mcuSoundEventsPromise;
}

function mcuRenderSoundExplorer(body, state) {
    state.query = state.query || '';
    state.category = state.category || '';
    state.volume = state.volume ?? 0.8;
    state.pitch = state.pitch ?? 1;
    body.innerHTML = `
        <div class="mcu-card mcu-sticky">
            <div class="mcu-row">
                <input type="search" class="mcu-input mcu-grow" id="mcu-snd-search" placeholder="${escapeAttr(t('mcu_snd_search'))}" spellcheck="false">
                <span class="mcu-muted" id="mcu-snd-count"></span>
                <button type="button" class="mcu-btn mcu-btn-small" id="mcu-snd-stop" title="${escapeAttr(t('mcu_stop'))}"><i class="bi bi-stop-fill"></i></button>
            </div>
            <div class="mcu-chips" id="mcu-snd-cats"></div>
            <div class="mcu-row">
                <label class="mcu-label" for="mcu-snd-volume">${escapeHtml(t('mcu_snd_volume'))}</label>
                <input type="range" id="mcu-snd-volume" min="0" max="1" step="0.05" class="mcu-grow">
                <label class="mcu-label" for="mcu-snd-pitch">${escapeHtml(t('mcu_snd_pitch'))}</label>
                <input type="range" id="mcu-snd-pitch" min="0.5" max="2" step="0.05" class="mcu-grow">
                <strong class="mcu-value" id="mcu-snd-pitch-label"></strong>
            </div>
        </div>
        <div id="mcu-snd-list" class="mcu-sound-list">${mcuSpinner()}</div>`;
    const list = body.querySelector('#mcu-snd-list');
    const search = body.querySelector('#mcu-snd-search');
    const volume = body.querySelector('#mcu-snd-volume');
    const pitch = body.querySelector('#mcu-snd-pitch');
    search.value = state.query;
    volume.value = state.volume;
    pitch.value = state.pitch;
    let events = [];
    let filtered = [];
    let shown = 0;
    let cancelled = false;

    const command = (event) => `/playsound minecraft:${event} master @s ~ ~ ~ ${Number(state.volume.toFixed(2))} ${Number(state.pitch.toFixed(2))}`;
    const rowHtml = (ev, index) => `
        <div class="mcu-sound" data-index="${index}">
            <div class="mcu-sound-main">
                <code>${escapeHtml(ev.event)}</code>
                ${ev.subtitle ? `<small>${escapeHtml(ev.subtitle)}</small>` : ''}
            </div>
            <div class="mcu-sound-variants">
                ${ev.sounds.slice(0, 12).map((file, i) => `<button type="button" class="mcu-play" data-file="${escapeAttr(file)}" title="${escapeAttr(file)}"><i class="bi bi-play-fill"></i>${ev.sounds.length > 1 ? i + 1 : ''}</button>`).join('')}
                ${ev.sounds.length > 12 ? `<span class="mcu-muted">+${ev.sounds.length - 12}</span>` : ''}
            </div>
            <button type="button" class="mcu-icon-btn" data-command="${index}" title="${escapeAttr(t('mcu_snd_copy_command'))}"><i class="bi bi-clipboard"></i></button>
        </div>`;
    const showMore = () => {
        const next = filtered.slice(shown, shown + 80);
        list.querySelector('.mcu-more')?.remove();
        list.insertAdjacentHTML('beforeend', next.map((ev, i) => rowHtml(ev, shown + i)).join(''));
        shown += next.length;
        if (shown < filtered.length) {
            list.insertAdjacentHTML('beforeend', `<button type="button" class="mcu-btn mcu-more">${escapeHtml(mt('mcu_show_more', { count: filtered.length - shown }))}</button>`);
        }
    };
    const applyFilter = () => {
        const q = state.query.trim().toLowerCase();
        filtered = events.filter(ev => (!state.category || ev.event.startsWith(state.category + '.'))
            && (!q || ev.event.includes(q) || (ev.subtitle || '').toLowerCase().includes(q)));
        body.querySelector('#mcu-snd-count').textContent = mt('mcu_snd_count', { count: filtered.length });
        body.querySelectorAll('[data-cat]').forEach(b => b.classList.toggle('active', b.dataset.cat === state.category));
        list.innerHTML = filtered.length ? '' : `<div class="mcu-empty-small">${escapeHtml(t('mcu_snd_none'))}</div>`;
        shown = 0;
        showMore();
    };
    list.addEventListener('click', async (e) => {
        if (e.target.closest('.mcu-more')) { showMore(); return; }
        const copy = e.target.closest('[data-command]');
        if (copy) { mcuCopy(command(filtered[Number(copy.dataset.command)].event)); return; }
        const play = e.target.closest('.mcu-play');
        if (!play) return;
        play.classList.add('playing');
        setTimeout(() => play.classList.remove('playing'), 400);
        mcuPlaySounds([{ name: play.dataset.file, volume: state.volume, pitch: state.pitch }], { replace: true });
    });
    body.querySelector('#mcu-snd-stop').addEventListener('click', mcuStopSounds);
    search.addEventListener('input', () => { state.query = search.value; applyFilter(); });
    volume.addEventListener('input', () => { state.volume = Number(volume.value); });
    const updatePitch = () => { body.querySelector('#mcu-snd-pitch-label').textContent = state.pitch.toFixed(2); };
    pitch.addEventListener('input', () => { state.pitch = Number(pitch.value); updatePitch(); });
    updatePitch();
    mcuLoadSoundEvents().then(loaded => {
        if (cancelled) return;
        events = loaded;
        const categories = [...new Set(events.map(ev => ev.event.split('.')[0]))].sort();
        body.querySelector('#mcu-snd-cats').innerHTML = [`<button type="button" class="mcu-chip" data-cat="">${escapeHtml(t('mcu_all'))}</button>`,
            ...categories.map(c => `<button type="button" class="mcu-chip" data-cat="${escapeAttr(c)}">${escapeHtml(c)}</button>`)].join('');
        body.querySelectorAll('[data-cat]').forEach(b => b.addEventListener('click', () => { state.category = b.dataset.cat; applyFilter(); }));
        applyFilter();
    }).catch(error => {
        if (!cancelled) list.innerHTML = `<div class="mcu-error">${escapeHtml(String(error))}</div>`;
    });
    return () => { cancelled = true; mcuStopSounds(); };
}

// ── Notenblöcke ─────────────────────────────────────────────────────────────

// octave = Oktave des tiefsten Tons (0 Klicks = Fis)
const MCU_NOTE_INSTRUMENTS = [
    { id: 'harp', octave: 3 }, { id: 'bass', octave: 1 }, { id: 'guitar', octave: 2 }, { id: 'flute', octave: 4 },
    { id: 'bell', octave: 5 }, { id: 'chime', octave: 5 }, { id: 'xylophone', octave: 5 }, { id: 'iron_xylophone', octave: 3 },
    { id: 'cow_bell', octave: 4 }, { id: 'didgeridoo', octave: 1 }, { id: 'bit', octave: 3 }, { id: 'banjo', octave: 3 },
    { id: 'pling', octave: 3 }, { id: 'basedrum', percussion: true }, { id: 'snare', percussion: true }, { id: 'hat', percussion: true }
];

const MCU_NOTE_NAMES = ['F♯', 'G', 'G♯', 'A', 'A♯', 'B', 'C', 'C♯', 'D', 'D♯', 'E', 'F'];
const MCU_WHITE_NOTES = [1, 3, 5, 6, 8, 10, 11, 13, 15, 17, 18, 20, 22, 23];

function mcuNoteName(clicks, instrument) {
    if (instrument?.percussion) return mt('mcu_nb_level', { level: clicks });
    return `${MCU_NOTE_NAMES[clicks % 12]}${(instrument?.octave ?? 3) + Math.floor((clicks + 6) / 12)}`;
}

const MCU_NOTE_SONGS = [
    { label: 'Ode to Joy', notes: [10, 10, 11, 13, 13, 11, 10, 8, 6, 6, 8, 10, 10, null, 8, 8, null, null, 10, 10, 11, 13, 13, 11, 10, 8, 6, 6, 8, 10, 8, null, 6, 6] },
    { label: 'Twinkle Twinkle Little Star', notes: [6, 6, 13, 13, 15, 15, 13, null, 11, 11, 10, 10, 8, 8, 6, null, 13, 13, 11, 11, 10, 10, 8, null, 13, 13, 11, 11, 10, 10, 8] },
    { label: 'Alle meine Entchen', notes: [6, 8, 10, 11, 13, null, 13, null, 15, 15, 15, 15, 13, null, null, null, 15, 15, 15, 15, 13, null, null, null, 11, 11, 11, 11, 10, null, 10, null, 8, 8, 8, 8, 6] },
    { label: 'mcu_nb_scale', key: true, notes: [6, 8, 10, 11, 13, 15, 17, 18] }
];

const mcuPitch = (clicks) => Math.pow(2, (clicks - 12) / 12);

function mcuRenderNoteBlocks(body, state) {
    state.instrument = state.instrument || 'harp';
    state.song = state.song || [];
    state.record = state.record ?? true;
    state.delay = state.delay || 2;
    body.innerHTML = `
        <div class="mcu-card">
            <div class="mcu-chips" id="mcu-nb-instruments">
                ${MCU_NOTE_INSTRUMENTS.map(inst => `<button type="button" class="mcu-chip" data-inst="${inst.id}">${escapeHtml(t(`mcu_nb_inst_${inst.id}`))}</button>`).join('')}
            </div>
            <p class="mcu-muted" id="mcu-nb-block"></p>
            <div class="mcu-piano-wrap"><div class="mcu-piano" id="mcu-nb-piano"></div></div>
            <div class="mcu-nb-current" id="mcu-nb-current">${escapeHtml(t('mcu_nb_click_key'))}</div>
        </div>
        <div class="mcu-card">
            <div class="mcu-row mcu-wrap">
                <label class="mcu-check"><input type="checkbox" id="mcu-nb-record"> ${escapeHtml(t('mcu_nb_record'))}</label>
                <span class="mcu-grow"></span>
                <label class="mcu-label" for="mcu-nb-delay">${escapeHtml(t('mcu_nb_repeater'))}</label>
                <select id="mcu-nb-delay" class="mcu-input mcu-input-small">
                    ${[1, 2, 3, 4].map(d => `<option value="${d}">${escapeHtml(mt('mcu_nb_ticks', { ticks: d, seconds: mcuNumber(d / 10, 1) }))}</option>`).join('')}
                </select>
                <select id="mcu-nb-presets" class="mcu-input mcu-input-small">
                    <option value="">${escapeHtml(t('mcu_nb_load_template'))}</option>
                    ${MCU_NOTE_SONGS.map((s, i) => `<option value="${i}">${escapeHtml(s.key ? t(s.label) : s.label)}</option>`).join('')}
                </select>
            </div>
            <div class="mcu-song" id="mcu-nb-song"></div>
            <div class="mcu-row mcu-wrap">
                <button type="button" class="mcu-btn mcu-btn-primary" id="mcu-nb-play"><i class="bi bi-play-fill"></i> ${escapeHtml(t('mcu_play'))}</button>
                <button type="button" class="mcu-btn" id="mcu-nb-rest"><i class="bi bi-pause"></i> ${escapeHtml(t('mcu_nb_add_rest'))}</button>
                <button type="button" class="mcu-btn" id="mcu-nb-undo"><i class="bi bi-arrow-counterclockwise"></i> ${escapeHtml(t('mcu_nb_remove_last'))}</button>
                <button type="button" class="mcu-btn" id="mcu-nb-clear"><i class="bi bi-trash"></i> ${escapeHtml(t('mcu_nb_clear'))}</button>
            </div>
        </div>
        ${mcuOutput('mcu-nb-plan', t('mcu_nb_plan'), { save: true })}`;
    const piano = body.querySelector('#mcu-nb-piano');
    const songBox = body.querySelector('#mcu-nb-song');
    const current = body.querySelector('#mcu-nb-current');
    const playButton = body.querySelector('#mcu-nb-play');
    let playback = null;
    let files = {};

    const instrument = () => MCU_NOTE_INSTRUMENTS.find(i => i.id === state.instrument);
    const instName = (inst) => t(`mcu_nb_inst_${inst.id}`);
    const blockName = (inst) => t(`mcu_nb_block_${inst.id}`);
    const renderPiano = () => {
        const inst = instrument();
        body.querySelectorAll('[data-inst]').forEach(b => b.classList.toggle('active', b.dataset.inst === state.instrument));
        body.querySelector('#mcu-nb-block').innerHTML = escapeHtml(mt('mcu_nb_block_below', { block: blockName(inst) }))
            + (inst.percussion ? '' : ` · ${escapeHtml(mt('mcu_nb_range', { from: mcuNoteName(0, inst), to: mcuNoteName(24, inst) }))}`);
        const whites = MCU_WHITE_NOTES.map((n, i) => `<button type="button" class="mcu-key white" data-clicks="${n}" style="left:calc(var(--mcu-key) * ${i + 0.5})"><span>${n}</span><small>${mcuNoteName(n, inst)}</small></button>`);
        const blacks = [];
        for (let n = 0; n <= 24; n++) {
            if (MCU_WHITE_NOTES.includes(n)) continue;
            const nextWhite = MCU_WHITE_NOTES.findIndex(w => w > n);
            const index = nextWhite === -1 ? MCU_WHITE_NOTES.length : nextWhite;
            blacks.push(`<button type="button" class="mcu-key black" data-clicks="${n}" style="left:calc(var(--mcu-key) * ${index + 0.5} - var(--mcu-black) / 2)"><span>${n}</span></button>`);
        }
        piano.innerHTML = whites.join('') + blacks.join('');
    };
    const planText = () => {
        const lines = state.song.map((note, i) => {
            const step = String(i + 1).padStart(3);
            if (!note) return `${step}. ${t('mcu_nb_plan_rest')}`;
            const inst = MCU_NOTE_INSTRUMENTS.find(x => x.id === note.inst);
            return `${step}. ${mt('mcu_nb_plan_line', { instrument: instName(inst), clicks: note.clicks, note: mcuNoteName(note.clicks, inst), block: blockName(inst) })}`;
        });
        if (!lines.length) return t('mcu_nb_plan_empty');
        return [mt('mcu_nb_plan_intro', { ticks: state.delay }), '', ...lines].join('\n');
    };
    const renderSong = () => {
        songBox.innerHTML = state.song.length
            ? state.song.map((note, i) => {
                if (!note) return `<span class="mcu-song-note rest" data-step="${i}">·</span>`;
                const inst = MCU_NOTE_INSTRUMENTS.find(x => x.id === note.inst);
                return `<span class="mcu-song-note" data-step="${i}" title="${escapeAttr(instName(inst))}">${note.clicks}<small>${escapeHtml(mcuNoteName(note.clicks, inst))}</small></span>`;
            }).join('')
            : `<span class="mcu-muted">${escapeHtml(t('mcu_nb_song_empty'))}</span>`;
        body.querySelector('#mcu-nb-plan').textContent = planText();
    };
    const fileFor = (instId) => files[instId];
    const stop = () => {
        if (playback) {
            clearInterval(playback.timer);
            playback = null;
            mcuStopSounds();
        }
        playButton.innerHTML = `<i class="bi bi-play-fill"></i> ${escapeHtml(t('mcu_play'))}`;
        songBox.querySelectorAll('.playing').forEach(n => n.classList.remove('playing'));
    };
    const play = async () => {
        if (playback) { stop(); return; }
        if (!state.song.length) return;
        const step = state.delay * 100;
        const sounds = state.song
            .map((note, i) => note && fileFor(note.inst) ? { name: fileFor(note.inst), pitch: mcuPitch(note.clicks), volume: 0.8, at_ms: i * step } : null)
            .filter(Boolean);
        if (!sounds.length || !(await mcuPlaySounds(sounds, { replace: true }))) return;
        const start = performance.now();
        playback = {
            timer: setInterval(() => {
                const index = Math.floor((performance.now() - start) / step);
                songBox.querySelectorAll('.mcu-song-note').forEach(n => n.classList.toggle('playing', Number(n.dataset.step) === index));
                if (index >= state.song.length) stop();
            }, 40)
        };
        playButton.innerHTML = `<i class="bi bi-stop-fill"></i> ${escapeHtml(t('mcu_stop'))}`;
    };

    body.querySelector('#mcu-nb-instruments').addEventListener('click', (e) => {
        const btn = e.target.closest('[data-inst]');
        if (btn) { state.instrument = btn.dataset.inst; renderPiano(); }
    });
    piano.addEventListener('pointerdown', (e) => {
        const key = e.target.closest('.mcu-key');
        if (!key) return;
        key.classList.add('pressed');
        setTimeout(() => key.classList.remove('pressed'), 150);
        const clicks = Number(key.dataset.clicks);
        const inst = instrument();
        current.innerHTML = `<strong>${escapeHtml(mt('mcu_nb_clicks', { clicks }))}</strong> · ${escapeHtml(mcuNoteName(clicks, inst))} · ${escapeHtml(instName(inst))}`;
        if (fileFor(inst.id)) mcuPlaySounds([{ name: fileFor(inst.id), pitch: mcuPitch(clicks), volume: 0.8 }]);
        if (state.record) {
            state.song.push({ inst: inst.id, clicks });
            renderSong();
        }
    });
    const record = body.querySelector('#mcu-nb-record');
    record.checked = state.record;
    record.addEventListener('change', () => { state.record = record.checked; });
    const delay = body.querySelector('#mcu-nb-delay');
    delay.value = state.delay;
    delay.addEventListener('change', () => { state.delay = Number(delay.value); renderSong(); });
    body.querySelector('#mcu-nb-presets').addEventListener('change', (e) => {
        const song = MCU_NOTE_SONGS[Number(e.target.value)];
        e.target.value = '';
        if (!song) return;
        stop();
        state.song = song.notes.map(clicks => (clicks === null ? null : { inst: state.instrument, clicks }));
        renderSong();
    });
    playButton.addEventListener('click', play);
    body.querySelector('#mcu-nb-rest').addEventListener('click', () => { state.song.push(null); renderSong(); });
    body.querySelector('#mcu-nb-undo').addEventListener('click', () => { state.song.pop(); renderSong(); });
    body.querySelector('#mcu-nb-clear').addEventListener('click', () => { stop(); state.song = []; renderSong(); });
    body.querySelector('[data-save="mcu-nb-plan"]').addEventListener('click', () => mcuSave('noteblock-song.txt', { text: planText() }));
    renderPiano();
    renderSong();

    let cancelled = false;
    mcuLoadSoundEvents().then(events => {
        if (cancelled) return;
        for (const inst of MCU_NOTE_INSTRUMENTS) {
            const event = events.find(ev => ev.event === `block.note_block.${inst.id}`);
            if (event) files[inst.id] = event.sounds[0];
        }
    }).catch(error => {
        if (!cancelled) current.innerHTML = `<span class="mcu-bad">${escapeHtml(String(error))}</span>`;
    });
    return () => { cancelled = true; stop(); };
}

mcuRegister({
    id: 'sounds',
    icon: 'bi-music-note-beamed',
    name: 'mcu_sounds_name',
    desc: 'mcu_sounds_desc',
    render(body, state) {
        return mcuTabs(body, state, [
            { id: 'explorer', label: 'mcu_tab_sounds', icon: 'bi-volume-up', render: mcuRenderSoundExplorer },
            { id: 'noteblocks', label: 'mcu_tab_noteblocks', icon: 'bi-music-note-list', render: mcuRenderNoteBlocks }
        ]);
    }
});
