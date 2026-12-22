/**
 * MC Utilities – Welt: Koordinaten (Nether, Chunks, Schleim-Chunks), Tageszeit, Inventar-Slots.
 */

/** Seed wie im Spiel: Zahl oder Text (Java String.hashCode). */
function mcuParseSeed(text) {
    const value = text.trim();
    if (!value) return null;
    if (/^-?\d+$/.test(value)) return BigInt.asIntN(64, BigInt(value));
    let hash = 0;
    for (const ch of value) hash = (Math.imul(31, hash) + ch.charCodeAt(0)) | 0;
    return BigInt(hash);
}

/** Schleim-Chunk-Prüfung der Java Edition (java.util.Random wird nachgebildet). */
function mcuIsSlimeChunk(seed, chunkX, chunkZ) {
    const i32 = (v) => BigInt.asIntN(32, v);
    const x = BigInt(chunkX);
    const z = BigInt(chunkZ);
    const mixed = BigInt.asIntN(64, seed + i32(x * x * 0x4c1906n) + i32(x * 0x5ac0dbn) + i32(z * z) * 0x4307a7n + i32(z * 0x5f24fn)) ^ 0x3ad8025fn;
    const mask = (1n << 48n) - 1n;
    let state = (mixed ^ 0x5DEECE66Dn) & mask;
    const next31 = () => {
        state = (state * 0x5DEECE66Dn + 0xBn) & mask;
        return Number(state >> 17n);
    };
    let bits;
    let value;
    do {
        bits = next31();
        value = bits % 10;
    } while (bits - value + 9 > 0x7fffffff);
    return value === 0;
}

function mcuRenderCoordinates(body, state) {
    Object.assign(state, { x: state.x ?? 0, y: state.y ?? 64, z: state.z ?? 0, dimension: state.dimension || 'overworld', seed: state.seed ?? '' });
    body.innerHTML = `
        <div class="mcu-card">
            <div class="mcu-row mcu-wrap">
                <div class="mcu-segmented" id="mcu-co-dim">
                    <button type="button" data-value="overworld"><i class="bi bi-tree"></i> ${escapeHtml(t('mcu_co_overworld'))}</button>
                    <button type="button" data-value="nether"><i class="bi bi-fire"></i> Nether</button>
                </div>
                <div class="mcu-coords mcu-grow">
                    <label>X <input type="number" id="mcu-co-x" class="mcu-input"></label>
                    <label>Y <input type="number" id="mcu-co-y" class="mcu-input"></label>
                    <label>Z <input type="number" id="mcu-co-z" class="mcu-input"></label>
                </div>
            </div>
            <div class="mcu-kv" id="mcu-co-info"></div>
            <div id="mcu-co-commands"></div>
        </div>
        <div class="mcu-card">
            <h4>${escapeHtml(t('mcu_co_slime'))}</h4>
            <div class="mcu-row">
                <input type="text" id="mcu-co-seed" class="mcu-input mcu-grow" placeholder="${escapeAttr(t('mcu_co_seed'))}" spellcheck="false">
                <span id="mcu-co-slime" class="mcu-badge"></span>
            </div>
            <div class="mcu-slime-map" id="mcu-co-slime-map"></div>
            <p class="mcu-muted">${escapeHtml(t('mcu_co_slime_hint'))}</p>
        </div>`;
    const dim = body.querySelector('#mcu-co-dim');
    const update = () => {
        dim.querySelectorAll('button').forEach(b => b.classList.toggle('active', b.dataset.value === state.dimension));
        const { x, y, z } = state;
        const nether = state.dimension === 'nether';
        const other = nether ? { x: x * 8, z: z * 8, label: t('mcu_co_in_overworld') } : { x: Math.floor(x / 8), z: Math.floor(z / 8), label: t('mcu_co_in_nether') };
        const bx = Math.floor(x);
        const bz = Math.floor(z);
        const cx = Math.floor(bx / 16);
        const cz = Math.floor(bz / 16);
        body.querySelector('#mcu-co-info').innerHTML = `
            <div><span>${escapeHtml(other.label)}</span><strong data-copy-text="${other.x} ${y} ${other.z}">${other.x} / ${y} / ${other.z}</strong></div>
            <div><span>Chunk</span><strong>${cx}, ${cz}</strong></div>
            <div><span>${escapeHtml(t('mcu_co_in_chunk'))}</span><strong>${((bx % 16) + 16) % 16}, ${((bz % 16) + 16) % 16}</strong></div>
            <div><span>${escapeHtml(t('mcu_co_chunk_range'))}</span><strong>${cx * 16} … ${cx * 16 + 15}, ${cz * 16} … ${cz * 16 + 15}</strong></div>
            <div><span>${escapeHtml(t('mcu_co_section'))}</span><strong>${Math.floor(y / 16)}</strong></div>
            <div><span>${escapeHtml(t('mcu_co_region'))}</span><strong class="mcu-mono">r.${Math.floor(cx / 32)}.${Math.floor(cz / 32)}.mca</strong></div>
            <div><span>${escapeHtml(t('mcu_co_distance'))}</span><strong>${escapeHtml(mt('mcu_co_blocks', { count: mcuNumber(Math.round(Math.hypot(x, z))) }))}</strong></div>`;
        const here = nether ? 'minecraft:the_nether' : 'minecraft:overworld';
        const there = nether ? 'minecraft:overworld' : 'minecraft:the_nether';
        const commands = [`/tp @s ${x} ${y} ${z}`, `/execute in ${here} run tp @s ${x} ${y} ${z}`, `/execute in ${there} run tp @s ${other.x} ${y} ${other.z}`];
        body.querySelector('#mcu-co-commands').innerHTML = commands.map(cmd => `<div class="mcu-command" data-copy-text="${escapeAttr(cmd)}"><code>${escapeHtml(cmd)}</code><i class="bi bi-clipboard"></i></div>`).join('');

        const seed = mcuParseSeed(state.seed);
        const badge = body.querySelector('#mcu-co-slime');
        const map = body.querySelector('#mcu-co-slime-map');
        if (seed === null || nether) {
            badge.textContent = t(nether ? 'mcu_co_slime_overworld_only' : 'mcu_co_enter_seed');
            badge.className = 'mcu-badge';
            map.innerHTML = '';
            return;
        }
        const slime = mcuIsSlimeChunk(seed, cx, cz);
        badge.textContent = t(slime ? 'mcu_co_is_slime' : 'mcu_co_not_slime');
        badge.className = `mcu-badge ${slime ? 'good' : ''}`;
        const cells = [];
        for (let dz = -7; dz <= 7; dz++) {
            for (let dx = -7; dx <= 7; dx++) {
                const isSlime = mcuIsSlimeChunk(seed, cx + dx, cz + dz);
                cells.push(`<span class="${isSlime ? 'slime' : ''} ${dx === 0 && dz === 0 ? 'here' : ''}" title="Chunk ${cx + dx}, ${cz + dz}"></span>`);
            }
        }
        map.innerHTML = cells.join('');
    };
    dim.addEventListener('click', (e) => {
        const btn = e.target.closest('button');
        if (btn) { state.dimension = btn.dataset.value; update(); }
    });
    for (const key of ['x', 'y', 'z']) {
        const input = body.querySelector(`#mcu-co-${key}`);
        input.value = state[key];
        input.addEventListener('input', () => { state[key] = Number(input.value) || 0; update(); });
    }
    const seedInput = body.querySelector('#mcu-co-seed');
    seedInput.value = state.seed;
    seedInput.addEventListener('input', () => { state.seed = seedInput.value; update(); });
    update();
}

// ── Tageszeit ───────────────────────────────────────────────────────────────

const MCU_DAY_EVENTS = [
    { tick: 0, label: 'mcu_day_ev_morning' },
    { tick: 1000, label: 'mcu_day_ev_day', command: 'day' },
    { tick: 6000, label: 'mcu_day_ev_noon', command: 'noon' },
    { tick: 12000, label: 'mcu_day_ev_sunset' },
    { tick: 12542, label: 'mcu_day_ev_beds' },
    { tick: 13000, label: 'mcu_day_ev_night', command: 'night' },
    { tick: 13188, label: 'mcu_day_ev_mobs' },
    { tick: 18000, label: 'mcu_day_ev_midnight', command: 'midnight' },
    { tick: 22812, label: 'mcu_day_ev_mobs_end' },
    { tick: 23000, label: 'mcu_day_ev_sunrise' },
    { tick: 23460, label: 'mcu_day_ev_beds_end' }
];

function mcuTickToClock(tick) {
    const minutes = Math.floor(((tick / 1000 + 6) % 24) * 60);
    return `${String(Math.floor(minutes / 60)).padStart(2, '0')}:${String(minutes % 60).padStart(2, '0')}`;
}

function mcuClockToTick(clock) {
    const match = /^(\d{1,2}):(\d{2})$/.exec(clock.trim());
    if (!match) return null;
    const hours = Number(match[1]) + Number(match[2]) / 60;
    if (hours >= 24) return null;
    return Math.round(((hours - 6 + 24) % 24) * 1000);
}

function mcuDayPhase(tick) {
    if (tick < 12000) return { label: 'mcu_day_phase_day', icon: 'bi-sun' };
    if (tick < 13000) return { label: 'mcu_day_phase_sunset', icon: 'bi-sunset' };
    if (tick < 23000) return { label: 'mcu_day_phase_night', icon: 'bi-moon-stars' };
    return { label: 'mcu_day_phase_sunrise', icon: 'bi-sunrise' };
}

function mcuDrawDayDial(canvas, tick) {
    const ctx = canvas.getContext('2d');
    const size = canvas.width;
    const c = size / 2;
    ctx.clearRect(0, 0, size, size);
    const daylight = mcuClamp((Math.cos(((tick - 6000) / 24000) * Math.PI * 2) + 0.25) / 1.25, 0, 1);
    const gradient = ctx.createRadialGradient(c, c, size * 0.05, c, c, size * 0.48);
    gradient.addColorStop(0, mcuRgbToHex([20 + 100 * daylight, 24 + 150 * daylight, 48 + 200 * daylight]));
    gradient.addColorStop(1, mcuRgbToHex([10 + 60 * daylight, 12 + 90 * daylight, 30 + 140 * daylight]));
    ctx.fillStyle = gradient;
    ctx.beginPath();
    ctx.arc(c, c, size * 0.48, 0, Math.PI * 2);
    ctx.fill();
    ctx.fillStyle = 'rgba(70, 120, 50, 0.85)';
    ctx.beginPath();
    ctx.arc(c, c, size * 0.48, 0, Math.PI);
    ctx.fill();
    const angle = ((tick - 6000) / 24000) * Math.PI * 2 - Math.PI / 2;
    const r = size * 0.36;
    ctx.fillStyle = '#FFE15A';
    ctx.fillRect(c + Math.cos(angle) * r - size * 0.06, c + Math.sin(angle) * r - size * 0.06, size * 0.12, size * 0.12);
    ctx.fillStyle = '#E8ECF5';
    ctx.fillRect(c - Math.cos(angle) * r - size * 0.045, c - Math.sin(angle) * r - size * 0.045, size * 0.09, size * 0.09);
    ctx.strokeStyle = 'rgba(255, 255, 255, 0.2)';
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.arc(c, c, size * 0.48, 0, Math.PI * 2);
    ctx.stroke();
}

function mcuRenderDaylight(body, state) {
    state.tick = state.tick ?? 6000;
    body.innerHTML = `
        <div class="mcu-day-layout">
            <div class="mcu-card mcu-center">
                <canvas id="mcu-day-dial" width="200" height="200"></canvas>
                <div class="mcu-day-clock"><i class="bi" id="mcu-day-icon"></i> <span id="mcu-day-clock"></span></div>
                <div class="mcu-muted" id="mcu-day-phase"></div>
            </div>
            <div class="mcu-card">
                <div class="mcu-form-grid">
                    <label class="mcu-label" for="mcu-day-range">Ticks</label>
                    <div class="mcu-row"><input type="range" id="mcu-day-range" min="0" max="23999" class="mcu-grow"><input type="number" id="mcu-day-ticks" class="mcu-input mcu-input-small" min="0" max="23999"></div>
                    <label class="mcu-label" for="mcu-day-time">${escapeHtml(t('mcu_day_time'))}</label>
                    <input type="text" id="mcu-day-time" class="mcu-input mcu-input-small" placeholder="HH:MM">
                </div>
                <div class="mcu-kv" id="mcu-day-info"></div>
                ${mcuOutput('mcu-day-command', t('mcu_command'))}
            </div>
        </div>
        <div class="mcu-card">
            <h4>${escapeHtml(t('mcu_day_timeline'))}</h4>
            <div class="mcu-day-events">
                ${MCU_DAY_EVENTS.map(ev => `
                    <button type="button" class="mcu-day-event" data-tick="${ev.tick}">
                        <strong>${ev.tick}</strong><span>${mcuTickToClock(ev.tick)}</span><span class="mcu-grow">${escapeHtml(t(ev.label))}</span>
                        ${ev.command ? `<code>/time set ${ev.command}</code>` : ''}
                    </button>`).join('')}
            </div>
        </div>`;
    const range = body.querySelector('#mcu-day-range');
    const ticks = body.querySelector('#mcu-day-ticks');
    const time = body.querySelector('#mcu-day-time');
    const update = (source) => {
        state.tick = mcuClamp(Math.round(state.tick), 0, 23999);
        if (source !== 'range') range.value = state.tick;
        if (source !== 'ticks') ticks.value = state.tick;
        if (source !== 'time') time.value = mcuTickToClock(state.tick);
        mcuDrawDayDial(body.querySelector('#mcu-day-dial'), state.tick);
        const phase = mcuDayPhase(state.tick);
        body.querySelector('#mcu-day-icon').className = `bi ${phase.icon}`;
        body.querySelector('#mcu-day-clock').textContent = mcuTickToClock(state.tick);
        body.querySelector('#mcu-day-phase').textContent = t(phase.label);
        const fmt = (s) => mt('mcu_day_duration', { min: Math.floor(s / 60), sec: Math.round(s % 60) });
        const hostile = state.tick >= 13188 && state.tick < 22812;
        const bed = state.tick >= 12542 && state.tick < 23460;
        body.querySelector('#mcu-day-info').innerHTML = `
            <div><span>${escapeHtml(t('mcu_day_since_start'))}</span><strong>${escapeHtml(fmt(state.tick / 20))}</strong></div>
            <div><span>${escapeHtml(t('mcu_day_until_night'))}</span><strong>${escapeHtml(fmt(((13000 - state.tick + 24000) % 24000) / 20))}</strong></div>
            <div><span>${escapeHtml(t('mcu_day_until_morning'))}</span><strong>${escapeHtml(fmt(((24000 - state.tick) % 24000) / 20))}</strong></div>
            <div><span>${escapeHtml(t('mcu_day_hostile'))}</span><strong>${escapeHtml(t(hostile ? 'mcu_day_spawn' : 'mcu_day_no_spawn'))}</strong></div>
            <div><span>${escapeHtml(t('mcu_day_beds'))}</span><strong>${escapeHtml(t(bed ? 'mcu_day_usable' : 'mcu_day_not_usable'))}</strong></div>`;
        body.querySelector('#mcu-day-command').textContent = `/time set ${state.tick}`;
    };
    range.addEventListener('input', () => { state.tick = Number(range.value); update('range'); });
    ticks.addEventListener('input', () => { state.tick = Number(ticks.value) || 0; update('ticks'); });
    time.addEventListener('change', () => {
        const tick = mcuClockToTick(time.value);
        if (tick === null) {
            showToast(t('mcu_day_time_format'), 'warning', 2500);
            return;
        }
        state.tick = tick;
        update('time');
    });
    body.querySelectorAll('[data-tick]').forEach(btn => btn.addEventListener('click', () => { state.tick = Number(btn.dataset.tick); update(); }));
    update();
}

// ── Inventar-Slots ──────────────────────────────────────────────────────────

const MCU_INVENTORIES = [
    {
        id: 'player', label: 'mcu_inv_player',
        sections: [
            { label: 'mcu_inv_armor', cols: 1, slots: [[103, 'armor.head'], [102, 'armor.chest'], [101, 'armor.legs'], [100, 'armor.feet']] },
            { label: 'mcu_inv_offhand', cols: 1, slots: [[-106, 'weapon.offhand']] },
            { label: 'mcu_inv_main', cols: 9, slots: Array.from({ length: 27 }, (_, i) => [9 + i, `inventory.${i}`]) },
            { label: 'mcu_inv_hotbar', cols: 9, slots: Array.from({ length: 9 }, (_, i) => [i, `hotbar.${i}`]) }
        ]
    },
    { id: 'chest', label: 'mcu_inv_chest', sections: [{ cols: 9, slots: Array.from({ length: 27 }, (_, i) => [i, `container.${i}`]) }] },
    { id: 'double', label: 'mcu_inv_double', sections: [{ cols: 9, slots: Array.from({ length: 54 }, (_, i) => [i, `container.${i}`]) }] },
    { id: 'dispenser', label: 'mcu_inv_dispenser', sections: [{ cols: 3, slots: Array.from({ length: 9 }, (_, i) => [i, `container.${i}`]) }] },
    { id: 'hopper', label: 'mcu_inv_hopper', sections: [{ cols: 5, slots: Array.from({ length: 5 }, (_, i) => [i, `container.${i}`]) }] },
    {
        id: 'furnace', label: 'mcu_inv_furnace',
        sections: [
            { label: 'mcu_inv_input', cols: 1, slots: [[0, 'container.0']] },
            { label: 'mcu_inv_fuel', cols: 1, slots: [[1, 'container.1']] },
            { label: 'mcu_inv_result', cols: 1, slots: [[2, 'container.2']] }
        ]
    },
    {
        id: 'brewing', label: 'mcu_inv_brewing',
        sections: [
            { label: 'mcu_inv_input', cols: 1, slots: [[3, 'container.3']] },
            { label: 'mcu_inv_blaze', cols: 1, slots: [[4, 'container.4']] },
            { label: 'mcu_inv_bottles', cols: 3, slots: [[0, 'container.0'], [1, 'container.1'], [2, 'container.2']] }
        ]
    },
    { id: 'ender', label: 'mcu_inv_ender', sections: [{ cols: 9, slots: Array.from({ length: 27 }, (_, i) => [i, `enderchest.${i}`]) }] }
];

function mcuRenderInventorySlots(body, state) {
    state.inventory = state.inventory || 'player';
    state.mode = state.mode || 'number';
    body.innerHTML = `
        <div class="mcu-card">
            <div class="mcu-chips" id="mcu-inv-tabs">
                ${MCU_INVENTORIES.map(inv => `<button type="button" class="mcu-chip" data-inv="${inv.id}">${escapeHtml(t(inv.label))}</button>`).join('')}
            </div>
            <div class="mcu-segmented" id="mcu-inv-mode">
                <button type="button" data-value="number">${escapeHtml(t('mcu_inv_mode_number'))}</button>
                <button type="button" data-value="name">${escapeHtml(t('mcu_inv_mode_name'))}</button>
            </div>
        </div>
        <div class="mcu-card mcu-center">
            <div id="mcu-inv-view" class="mcu-inventory"></div>
            <div class="mcu-inv-info" id="mcu-inv-info">${escapeHtml(t('mcu_inv_hover'))}</div>
        </div>
        <div class="mcu-card">
            <ul class="mcu-list">
                <li><code>/item replace entity @s hotbar.0 with minecraft:diamond_sword</code></li>
                <li><code>/item replace block ~ ~-1 ~ container.4 with minecraft:apple</code></li>
                <li><code>/data get entity @s Inventory[{Slot:0b}]</code></li>
                <li>${escapeHtml(t('mcu_inv_plugin_hint'))}</li>
            </ul>
        </div>`;
    const view = body.querySelector('#mcu-inv-view');
    const info = body.querySelector('#mcu-inv-info');
    const render = () => {
        body.querySelectorAll('[data-inv]').forEach(b => b.classList.toggle('active', b.dataset.inv === state.inventory));
        body.querySelectorAll('#mcu-inv-mode button').forEach(b => b.classList.toggle('active', b.dataset.value === state.mode));
        const inv = MCU_INVENTORIES.find(i => i.id === state.inventory);
        view.className = `mcu-inventory mcu-inventory-${inv.id}`;
        view.innerHTML = inv.sections.map(section => `
            <div class="mcu-inv-section">
                ${section.label ? `<div class="mcu-inv-label">${escapeHtml(t(section.label))}</div>` : ''}
                <div class="mcu-inv-grid" style="grid-template-columns: repeat(${section.cols}, var(--mcu-slot))">
                    ${section.slots.map(([number, name]) => `
                        <button type="button" class="mcu-slot" data-number="${number}" data-name="${name}">
                            <span>${state.mode === 'number' ? number : name.split('.').pop()}</span>
                        </button>`).join('')}
                </div>
            </div>`).join('');
        view.querySelectorAll('.mcu-slot').forEach(slot => {
            slot.addEventListener('mouseenter', () => {
                info.textContent = mt('mcu_inv_slot_info', { number: slot.dataset.number, name: slot.dataset.name });
            });
            slot.addEventListener('click', () => mcuCopy(state.mode === 'number' ? slot.dataset.number : slot.dataset.name));
        });
    };
    body.querySelector('#mcu-inv-tabs').addEventListener('click', (e) => {
        const btn = e.target.closest('[data-inv]');
        if (btn) { state.inventory = btn.dataset.inv; render(); }
    });
    body.querySelector('#mcu-inv-mode').addEventListener('click', (e) => {
        const btn = e.target.closest('button');
        if (btn) { state.mode = btn.dataset.value; render(); }
    });
    render();
}

mcuRegister({
    id: 'world',
    icon: 'bi-globe2',
    name: 'mcu_world_name',
    desc: 'mcu_world_desc',
    render(body, state) {
        return mcuTabs(body, state, [
            { id: 'coordinates', label: 'mcu_tab_coordinates', icon: 'bi-geo-alt', render: mcuRenderCoordinates },
            { id: 'daylight', label: 'mcu_tab_daylight', icon: 'bi-brightness-high', render: mcuRenderDaylight },
            { id: 'slots', label: 'mcu_tab_slots', icon: 'bi-grid-3x3-gap', render: mcuRenderInventorySlots }
        ]);
    }
});
