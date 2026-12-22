/**
 * MC Utilities – Banner- und Feuerwerk-Designer mit Vorschau und /give-Befehlen.
 */

const MCU_DYES = [
    { id: 'white', hex: '#F9FFFE', firework: 0xF0F0F0 },
    { id: 'orange', hex: '#F9801D', firework: 0xEB8844 },
    { id: 'magenta', hex: '#C74EBD', firework: 0xC354CD },
    { id: 'light_blue', hex: '#3AB3DA', firework: 0x6689D3 },
    { id: 'yellow', hex: '#FED83D', firework: 0xDECF2A },
    { id: 'lime', hex: '#80C71F', firework: 0x41CD34 },
    { id: 'pink', hex: '#F38BAA', firework: 0xD88198 },
    { id: 'gray', hex: '#474F52', firework: 0x434343 },
    { id: 'light_gray', hex: '#9D9D97', firework: 0xABABAB },
    { id: 'cyan', hex: '#169C9C', firework: 0x287697 },
    { id: 'purple', hex: '#8932B8', firework: 0x7B2FBE },
    { id: 'blue', hex: '#3C44AA', firework: 0x253192 },
    { id: 'brown', hex: '#835432', firework: 0x51301A },
    { id: 'green', hex: '#5E7C16', firework: 0x3B511A },
    { id: 'red', hex: '#B02E26', firework: 0xB3312C },
    { id: 'black', hex: '#1D1D21', firework: 0x1E1B1B }
];

function mcuDye(id) {
    return MCU_DYES.find(d => d.id === id) || MCU_DYES[0];
}

function mcuDyeLabel(id) {
    return t(`mcu_dye_${id}`);
}

function mcuDyeSwatches(name, selected, { multi = false } = {}) {
    const isSelected = (id) => (multi ? selected.includes(id) : selected === id);
    return `<div class="mcu-dyes" data-dyes="${name}">${MCU_DYES.map(d => `
        <button type="button" class="mcu-dye ${isSelected(d.id) ? 'active' : ''}" data-dye="${d.id}" style="background:${d.hex}" title="${escapeAttr(mcuDyeLabel(d.id))}"></button>`).join('')}</div>`;
}

function mcuVersionSwitch() {
    return `
        <div class="mcu-segmented" data-cmd-version>
            <button type="button" data-value="new">Java 1.20.5+</button>
            <button type="button" data-value="legacy">Java 1.13 – 1.20.4</button>
        </div>`;
}

// ── Banner ──────────────────────────────────────────────────────────────────

// [Muster-ID, alter Code (bis 1.20.4), braucht Bannervorlage]
const MCU_BANNER_PATTERNS = [
    ['stripe_bottom', 'bs'], ['stripe_top', 'ts'], ['stripe_left', 'ls'], ['stripe_right', 'rs'], ['stripe_center', 'cs'],
    ['stripe_middle', 'ms'], ['stripe_downright', 'drs'], ['stripe_downleft', 'dls'], ['small_stripes', 'ss'], ['cross', 'cr'],
    ['straight_cross', 'sc'], ['triangle_bottom', 'bt'], ['triangle_top', 'tt'], ['triangles_bottom', 'bts'], ['triangles_top', 'tts'],
    ['diagonal_left', 'ld'], ['diagonal_right', 'rud'], ['diagonal_up_left', 'lud'], ['diagonal_up_right', 'rd'], ['circle', 'mc'],
    ['rhombus', 'mr'], ['half_vertical', 'vh'], ['half_vertical_right', 'vhr'], ['half_horizontal', 'hh'], ['half_horizontal_bottom', 'hhb'],
    ['square_bottom_left', 'bl'], ['square_bottom_right', 'br'], ['square_top_left', 'tl'], ['square_top_right', 'tr'], ['border', 'bo'],
    ['curly_border', 'cbo', true], ['gradient', 'gra'], ['gradient_up', 'gru'], ['bricks', 'bri', true], ['globe', 'glb', true],
    ['creeper', 'cre', true], ['skull', 'sku', true], ['flower', 'flo', true], ['mojang', 'moj', true], ['piglin', 'pig', true],
    ['flow', null, true], ['guster', null, true]
].map(([id, legacy, needsItem = false]) => ({ id, legacy, needsItem }));

function mcuBannerTexturePaths() {
    return ['entity/banner/banner_base', 'entity/banner_base', ...['base', ...MCU_BANNER_PATTERNS.map(p => p.id)].map(id => `entity/banner/${id}`)];
}

/** Stoffbereich (20×40) einer Banner-Textur, mit Farbstoff eingefärbt. */
function mcuTintBannerLayer(img, hex) {
    const canvas = document.createElement('canvas');
    canvas.width = 20;
    canvas.height = 40;
    const ctx = canvas.getContext('2d');
    ctx.imageSmoothingEnabled = false;
    const unit = img.width / 64;
    const draw = () => ctx.drawImage(img, unit, unit, 20 * unit, 40 * unit, 0, 0, 20, 40);
    draw();
    if (hex) {
        ctx.globalCompositeOperation = 'multiply';
        ctx.fillStyle = hex;
        ctx.fillRect(0, 0, 20, 40);
        ctx.globalCompositeOperation = 'destination-in';
        draw();
    }
    return canvas;
}

function mcuDrawBanner(canvas, base, layers) {
    const ctx = canvas.getContext('2d');
    ctx.imageSmoothingEnabled = false;
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    const tex = (id) => mcuTexture(null, `entity/banner/${id}`);
    const background = mcuTexture(null, 'entity/banner/banner_base') || mcuTexture(null, 'entity/banner_base');
    const scale = canvas.width / 20;
    const put = (layer) => ctx.drawImage(layer, 0, 0, 20 * scale, 40 * scale);
    if (background) put(mcuTintBannerLayer(background, null));
    if (tex('base')) put(mcuTintBannerLayer(tex('base'), mcuDye(base).hex));
    for (const layer of layers) {
        const img = tex(layer.pattern);
        if (img) put(mcuTintBannerLayer(img, mcuDye(layer.color).hex));
    }
}

function mcuBannerCommands(state) {
    const valid = state.layers.filter(l => MCU_BANNER_PATTERNS.some(p => p.id === l.pattern));
    if (state.version === 'legacy') {
        const supported = valid.filter(l => MCU_BANNER_PATTERNS.find(p => p.id === l.pattern).legacy);
        const colorIndex = (id) => MCU_DYES.findIndex(d => d.id === id);
        const patterns = supported.map(l => `{Pattern:"${MCU_BANNER_PATTERNS.find(p => p.id === l.pattern).legacy}",Color:${colorIndex(l.color)}}`).join(',');
        return {
            banner: `/give @p minecraft:${state.base}_banner{BlockEntityTag:{Patterns:[${patterns}]}}`,
            shield: `/give @p minecraft:shield{BlockEntityTag:{Base:${colorIndex(state.base)},Patterns:[${patterns}]}}`,
            warning: supported.length < valid.length ? t('mcu_bn_legacy_warning') : ''
        };
    }
    const patterns = valid.map(l => `{pattern:"minecraft:${l.pattern}",color:"${l.color}"}`).join(',');
    return {
        banner: `/give @p minecraft:${state.base}_banner[minecraft:banner_patterns=[${patterns}]]`,
        shield: `/give @p minecraft:shield[minecraft:base_color="${state.base}",minecraft:banner_patterns=[${patterns}]]`,
        warning: ''
    };
}

function mcuRenderBanner(body, state) {
    state.base = state.base || 'white';
    state.layers = state.layers || [{ pattern: 'creeper', color: 'black' }];
    state.version = state.version || 'new';
    state.selected = state.selected ?? 0;
    body.innerHTML = `
        <div class="mcu-banner-layout">
            <div class="mcu-card mcu-center">
                <canvas id="mcu-bn-preview" width="160" height="320" class="mcu-pixel"></canvas>
                <p class="mcu-muted" id="mcu-bn-count"></p>
            </div>
            <div class="mcu-banner-side">
                <div class="mcu-card">
                    <h4>${escapeHtml(t('mcu_bn_base'))}</h4>
                    <div id="mcu-bn-base"></div>
                </div>
                <div class="mcu-card">
                    <div class="mcu-row"><h4 class="mcu-grow">${escapeHtml(t('mcu_bn_layers'))}</h4><button type="button" class="mcu-btn mcu-btn-small" id="mcu-bn-add"><i class="bi bi-plus"></i> ${escapeHtml(t('mcu_bn_add_layer'))}</button></div>
                    <div id="mcu-bn-layers" class="mcu-layers"></div>
                </div>
                <div class="mcu-card">
                    <h4 id="mcu-bn-edit-title"></h4>
                    <div id="mcu-bn-colors"></div>
                    <div id="mcu-bn-patterns" class="mcu-pattern-grid"></div>
                </div>
            </div>
        </div>
        <div class="mcu-card">
            ${mcuVersionSwitch()}
            ${mcuOutput('mcu-bn-banner', t('mcu_bn_banner'))}
            ${mcuOutput('mcu-bn-shield', t('mcu_bn_shield'))}
            <p class="mcu-muted" id="mcu-bn-warning"></p>
        </div>`;
    const preview = body.querySelector('#mcu-bn-preview');
    let ready = false;

    const renderPatterns = () => {
        const layer = state.layers[state.selected];
        const box = body.querySelector('#mcu-bn-patterns');
        body.querySelector('#mcu-bn-edit-title').textContent = layer ? mt('mcu_bn_layer_edit', { number: state.selected + 1 }) : t('mcu_bn_pick_layer');
        body.querySelector('#mcu-bn-colors').innerHTML = layer ? mcuDyeSwatches('layer', layer.color) : '';
        box.innerHTML = MCU_BANNER_PATTERNS.filter(p => !ready || mcuTexture(null, `entity/banner/${p.id}`)).map(p => `
            <button type="button" class="mcu-pattern ${layer?.pattern === p.id ? 'active' : ''}" data-pattern="${p.id}" title="${escapeAttr(t(`mcu_bn_pattern_${p.id}`))}${p.needsItem ? ` (${escapeAttr(t('mcu_bn_needs_item'))})` : ''}">
                <canvas width="20" height="40"></canvas>
                ${p.needsItem ? '<i class="bi bi-star-fill"></i>' : ''}
            </button>`).join('');
        if (ready) {
            box.querySelectorAll('[data-pattern]').forEach(btn => mcuDrawBanner(btn.querySelector('canvas'), 'gray', [{ pattern: btn.dataset.pattern, color: 'white' }]));
        }
        body.querySelector('#mcu-bn-colors [data-dyes]')?.addEventListener('click', (e) => {
            const dye = e.target.closest('[data-dye]');
            if (!dye || !layer) return;
            layer.color = dye.dataset.dye;
            update();
        });
    };
    const renderLayers = () => {
        const box = body.querySelector('#mcu-bn-layers');
        box.innerHTML = state.layers.length ? state.layers.map((layer, i) => `
            <div class="mcu-layer ${i === state.selected ? 'active' : ''}" data-layer="${i}">
                <span class="mcu-swatch" style="background:${mcuDye(layer.color).hex}"></span>
                <span class="mcu-grow">${i + 1}. ${escapeHtml(t(`mcu_bn_pattern_${layer.pattern}`))} <small class="mcu-muted">${escapeHtml(mcuDyeLabel(layer.color))}</small></span>
                <button type="button" class="mcu-icon-btn" data-move="${i}" data-dir="-1" ${i === 0 ? 'disabled' : ''}><i class="bi bi-chevron-up"></i></button>
                <button type="button" class="mcu-icon-btn" data-move="${i}" data-dir="1" ${i === state.layers.length - 1 ? 'disabled' : ''}><i class="bi bi-chevron-down"></i></button>
                <button type="button" class="mcu-icon-btn" data-delete="${i}" title="${escapeAttr(t('mcu_remove'))}"><i class="bi bi-trash"></i></button>
            </div>`).join('') : `<p class="mcu-muted">${escapeHtml(t('mcu_bn_no_layers'))}</p>`;
    };
    const update = () => {
        body.querySelector('#mcu-bn-base').innerHTML = mcuDyeSwatches('base', state.base);
        body.querySelectorAll('[data-cmd-version] button').forEach(b => b.classList.toggle('active', b.dataset.value === state.version));
        renderLayers();
        renderPatterns();
        if (ready) mcuDrawBanner(preview, state.base, state.layers);
        const count = state.layers.length;
        body.querySelector('#mcu-bn-count').textContent = count > 6 ? mt('mcu_bn_too_many', { count }) : mt('mcu_bn_count', { count });
        const commands = mcuBannerCommands(state);
        body.querySelector('#mcu-bn-banner').textContent = commands.banner;
        body.querySelector('#mcu-bn-shield').textContent = commands.shield;
        body.querySelector('#mcu-bn-warning').textContent = commands.warning;
    };

    body.querySelector('#mcu-bn-base').addEventListener('click', (e) => {
        const dye = e.target.closest('[data-dye]');
        if (dye) { state.base = dye.dataset.dye; update(); }
    });
    body.querySelector('#mcu-bn-layers').addEventListener('click', (e) => {
        const del = e.target.closest('[data-delete]');
        const move = e.target.closest('[data-move]');
        if (del) {
            state.layers.splice(Number(del.dataset.delete), 1);
            state.selected = Math.min(state.selected, state.layers.length - 1);
        } else if (move) {
            const i = Number(move.dataset.move);
            const j = i + Number(move.dataset.dir);
            [state.layers[i], state.layers[j]] = [state.layers[j], state.layers[i]];
            state.selected = j;
        } else {
            const row = e.target.closest('[data-layer]');
            if (!row) return;
            state.selected = Number(row.dataset.layer);
        }
        update();
    });
    body.querySelector('#mcu-bn-patterns').addEventListener('click', (e) => {
        const btn = e.target.closest('[data-pattern]');
        if (!btn) return;
        if (!state.layers[state.selected]) {
            state.layers.push({ pattern: btn.dataset.pattern, color: 'black' });
            state.selected = state.layers.length - 1;
        } else {
            state.layers[state.selected].pattern = btn.dataset.pattern;
        }
        update();
    });
    body.querySelector('#mcu-bn-add').addEventListener('click', () => {
        if (state.layers.length >= 16) return;
        state.layers.push({ pattern: 'stripe_bottom', color: state.base === 'black' ? 'white' : 'black' });
        state.selected = state.layers.length - 1;
        update();
    });
    body.querySelector('[data-cmd-version]').addEventListener('click', (e) => {
        const btn = e.target.closest('button');
        if (btn) { state.version = btn.dataset.value; update(); }
    });
    update();
    let cancelled = false;
    mcuEnsureTextures(null, mcuBannerTexturePaths()).then(() => {
        if (cancelled) return;
        ready = true;
        if (!mcuTexture(null, 'entity/banner/base')) {
            preview.replaceWith(Object.assign(document.createElement('div'), { className: 'mcu-error', textContent: t('mcu_bn_textures_missing') }));
        }
        update();
    });
    return () => { cancelled = true; };
}

// ── Feuerwerk ───────────────────────────────────────────────────────────────

const MCU_FIREWORK_SHAPES = [
    { id: 'small_ball', legacy: 0, ingredient: null },
    { id: 'large_ball', legacy: 1, ingredient: 'mcu_fw_ing_fire_charge' },
    { id: 'star', legacy: 2, ingredient: 'mcu_fw_ing_gold_nugget' },
    { id: 'creeper', legacy: 3, ingredient: 'mcu_fw_ing_head' },
    { id: 'burst', legacy: 4, ingredient: 'mcu_fw_ing_feather' }
];

function mcuFireworkNbt(state, legacy) {
    const ints = (ids) => `[I;${ids.map(id => mcuDye(id).firework).join(',')}]`;
    const explosions = state.explosions.map(ex => {
        const shape = MCU_FIREWORK_SHAPES.find(s => s.id === ex.shape);
        const parts = legacy ? [`Type:${shape.legacy}`] : [`shape:"${ex.shape}"`];
        if (ex.colors.length) parts.push(`${legacy ? 'Colors' : 'colors'}:${ints(ex.colors)}`);
        if (ex.fades.length) parts.push(`${legacy ? 'FadeColors' : 'fade_colors'}:${ints(ex.fades)}`);
        if (ex.trail) parts.push(legacy ? 'Trail:1b' : 'has_trail:true');
        if (ex.twinkle) parts.push(legacy ? 'Flicker:1b' : 'has_twinkle:true');
        return `{${parts.join(',')}}`;
    }).join(',');
    return legacy ? `{Flight:${state.flight},Explosions:[${explosions}]}` : `{flight_duration:${state.flight},explosions:[${explosions}]}`;
}

function mcuFireworkCommands(state) {
    if (state.version === 'legacy') {
        const nbt = mcuFireworkNbt(state, true);
        return {
            give: `/give @p minecraft:firework_rocket{Fireworks:${nbt}} 16`,
            summon: `/summon minecraft:firework_rocket ~ ~1 ~ {LifeTime:30,FireworksItem:{id:"minecraft:firework_rocket",Count:1b,tag:{Fireworks:${nbt}}}}`
        };
    }
    const nbt = mcuFireworkNbt(state, false);
    return {
        give: `/give @p minecraft:firework_rocket[minecraft:fireworks=${nbt}] 16`,
        summon: `/summon minecraft:firework_rocket ~ ~1 ~ {LifeTime:30,FireworksItem:{id:"minecraft:firework_rocket",count:1,components:{"minecraft:fireworks":${nbt}}}}`
    };
}

function mcuFireworkVelocities(shape) {
    const list = [];
    if (shape === 'star') {
        const points = [];
        for (let i = 0; i < 10; i++) {
            const angle = -Math.PI / 2 + i * Math.PI / 5;
            const r = i % 2 === 0 ? 1 : 0.42;
            points.push([Math.cos(angle) * r, Math.sin(angle) * r]);
        }
        for (let i = 0; i < 10; i++) {
            const [ax, ay] = points[i];
            const [bx, by] = points[(i + 1) % 10];
            for (let t = 0; t < 1; t += 0.12) list.push([(ax + (bx - ax) * t) * 3.2, (ay + (by - ay) * t) * 3.2]);
        }
        return list;
    }
    if (shape === 'creeper') {
        const face = ['........', '.XX..XX.', '.XX..XX.', '...XX...', '..XXXX..', '..XXXX..', '..X..X..', '........'];
        face.forEach((row, y) => [...row].forEach((c, x) => { if (c === 'X') list.push([(x - 3.5) * 0.75, (y - 3.5) * 0.75]); }));
        return list;
    }
    const count = shape === 'large_ball' ? 130 : shape === 'burst' ? 90 : 60;
    const speed = shape === 'large_ball' ? 4.2 : 2.4;
    for (let i = 0; i < count; i++) {
        const angle = Math.random() * Math.PI * 2;
        const v = shape === 'burst' ? Math.random() * 4.5 : speed * (0.85 + Math.random() * 0.15);
        list.push([Math.cos(angle) * v, Math.sin(angle) * v - (shape === 'burst' ? 1.2 : 0)]);
    }
    return list;
}

function mcuStartFireworkPreview(canvas, getState) {
    const ctx = canvas.getContext('2d');
    let particles = [];
    let rocket = null;
    let frame = null;
    let wait = 20;
    const launch = () => {
        const state = getState();
        rocket = { x: canvas.width / 2 + (Math.random() - 0.5) * 80, y: canvas.height, vy: -4.2 - state.flight * 0.9, life: 34 + state.flight * 14 };
    };
    const explode = (x, y) => {
        for (const ex of getState().explosions) {
            const colors = ex.colors.length ? ex.colors : ['white'];
            for (const [vx, vy] of mcuFireworkVelocities(ex.shape)) {
                particles.push({
                    x, y, vx, vy, age: 0, life: 55 + Math.random() * 20,
                    color: mcuDye(colors[Math.floor(Math.random() * colors.length)]).hex,
                    fade: ex.fades.length ? mcuDye(ex.fades[Math.floor(Math.random() * ex.fades.length)]).hex : null,
                    trail: ex.trail, twinkle: ex.twinkle, history: []
                });
            }
        }
    };
    const tick = () => {
        ctx.fillStyle = 'rgba(8, 10, 24, 0.35)';
        ctx.fillRect(0, 0, canvas.width, canvas.height);
        if (rocket) {
            rocket.y += rocket.vy;
            rocket.vy *= 0.99;
            rocket.life--;
            ctx.fillStyle = '#ffd27a';
            ctx.fillRect(rocket.x - 1.5, rocket.y - 1.5, 3, 3);
            if (rocket.life <= 0) {
                explode(rocket.x, rocket.y);
                rocket = null;
                wait = 110;
            }
        } else if (--wait <= 0) {
            launch();
        }
        particles = particles.filter(p => p.age < p.life);
        for (const p of particles) {
            p.age++;
            p.history.push([p.x, p.y]);
            if (p.history.length > 6) p.history.shift();
            p.x += p.vx;
            p.y += p.vy;
            p.vx *= 0.93;
            p.vy = p.vy * 0.93 + 0.06;
            ctx.globalAlpha = (1 - p.age / p.life) * (p.twinkle && Math.random() < 0.4 ? 0.2 : 1);
            ctx.fillStyle = p.fade && p.age > p.life * 0.55 ? p.fade : p.color;
            if (p.trail) p.history.forEach(([hx, hy], i) => ctx.fillRect(hx, hy + i * 0.5, 1.5, 1.5));
            ctx.fillRect(p.x - 1.5, p.y - 1.5, 3, 3);
            ctx.globalAlpha = 1;
        }
        frame = requestAnimationFrame(tick);
    };
    ctx.fillStyle = '#080a18';
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    launch();
    frame = requestAnimationFrame(tick);
    return { fire: () => { if (!rocket) launch(); }, stop: () => cancelAnimationFrame(frame) };
}

function mcuRenderFirework(body, state) {
    state.flight = state.flight || 2;
    state.version = state.version || 'new';
    state.explosions = state.explosions || [{ shape: 'large_ball', colors: ['red', 'yellow'], fades: ['orange'], trail: true, twinkle: false }];
    body.innerHTML = `
        <div class="mcu-firework-layout">
            <div class="mcu-card mcu-center">
                <canvas id="mcu-fw-canvas" width="340" height="280" class="mcu-firework-canvas"></canvas>
                <button type="button" class="mcu-btn" id="mcu-fw-fire"><i class="bi bi-rocket-takeoff"></i> ${escapeHtml(t('mcu_fw_fire'))}</button>
            </div>
            <div class="mcu-card">
                <div class="mcu-row">
                    <label class="mcu-label">${escapeHtml(t('mcu_fw_flight'))}</label>
                    <div class="mcu-segmented" id="mcu-fw-flight">${[1, 2, 3].map(f => `<button type="button" data-value="${f}">${f}</button>`).join('')}</div>
                </div>
                <div id="mcu-fw-explosions"></div>
                <button type="button" class="mcu-btn mcu-btn-small" id="mcu-fw-add"><i class="bi bi-plus"></i> ${escapeHtml(t('mcu_fw_add'))}</button>
            </div>
        </div>
        <div class="mcu-card">
            ${mcuVersionSwitch()}
            ${mcuOutput('mcu-fw-give', t('mcu_fw_give'))}
            ${mcuOutput('mcu-fw-summon', t('mcu_fw_summon'))}
            <p class="mcu-muted" id="mcu-fw-recipe"></p>
        </div>`;
    const box = body.querySelector('#mcu-fw-explosions');
    const renderExplosions = () => {
        box.innerHTML = state.explosions.map((ex, i) => `
            <div class="mcu-explosion" data-explosion="${i}">
                <div class="mcu-row">
                    <strong class="mcu-grow">${escapeHtml(mt('mcu_fw_explosion', { number: i + 1 }))}</strong>
                    ${state.explosions.length > 1 ? `<button type="button" class="mcu-icon-btn" data-remove="${i}" title="${escapeAttr(t('mcu_remove'))}"><i class="bi bi-trash"></i></button>` : ''}
                </div>
                <div class="mcu-chips">${MCU_FIREWORK_SHAPES.map(s => `<button type="button" class="mcu-chip ${s.id === ex.shape ? 'active' : ''}" data-shape="${s.id}">${escapeHtml(t(`mcu_fw_shape_${s.id}`))}</button>`).join('')}</div>
                <div class="mcu-label">${escapeHtml(t('mcu_fw_colors'))}</div>
                ${mcuDyeSwatches('colors', ex.colors, { multi: true })}
                <div class="mcu-label">${escapeHtml(t('mcu_fw_fade'))}</div>
                ${mcuDyeSwatches('fades', ex.fades, { multi: true })}
                <div class="mcu-checks mcu-checks-inline">
                    <label><input type="checkbox" data-flag="trail" ${ex.trail ? 'checked' : ''}> ${escapeHtml(t('mcu_fw_trail'))}</label>
                    <label><input type="checkbox" data-flag="twinkle" ${ex.twinkle ? 'checked' : ''}> ${escapeHtml(t('mcu_fw_twinkle'))}</label>
                </div>
            </div>`).join('');
    };
    const updateOutput = () => {
        body.querySelectorAll('#mcu-fw-flight button').forEach(b => b.classList.toggle('active', Number(b.dataset.value) === state.flight));
        body.querySelectorAll('[data-cmd-version] button').forEach(b => b.classList.toggle('active', b.dataset.value === state.version));
        const commands = mcuFireworkCommands(state);
        body.querySelector('#mcu-fw-give').textContent = commands.give;
        body.querySelector('#mcu-fw-summon').textContent = commands.summon;
        const stars = state.explosions.map((ex, i) => {
            const shape = MCU_FIREWORK_SHAPES.find(s => s.id === ex.shape);
            const extras = [shape.ingredient ? t(shape.ingredient) : null, ex.trail ? t('mcu_fw_ing_diamond') : null, ex.twinkle ? t('mcu_fw_ing_glowstone') : null].filter(Boolean);
            const fade = ex.fades.length ? mt('mcu_fw_recipe_fade', { count: ex.fades.length }) : '';
            return mt('mcu_fw_recipe_star', { number: i + 1, dyes: ex.colors.length || 1, extras: extras.length ? ' + ' + extras.join(' + ') : '', fade });
        });
        body.querySelector('#mcu-fw-recipe').textContent = `${mt('mcu_fw_recipe', { flight: state.flight })} ${stars.join(' · ')}`;
    };
    box.addEventListener('click', (e) => {
        const card = e.target.closest('[data-explosion]');
        if (!card) return;
        const ex = state.explosions[Number(card.dataset.explosion)];
        const remove = e.target.closest('[data-remove]');
        const shape = e.target.closest('[data-shape]');
        const dye = e.target.closest('[data-dye]');
        if (remove) state.explosions.splice(Number(remove.dataset.remove), 1);
        else if (shape) ex.shape = shape.dataset.shape;
        else if (dye) {
            const list = ex[dye.closest('[data-dyes]').dataset.dyes];
            const index = list.indexOf(dye.dataset.dye);
            if (index >= 0) list.splice(index, 1);
            else if (list.length < 8) list.push(dye.dataset.dye);
        } else return;
        renderExplosions();
        updateOutput();
    });
    box.addEventListener('change', (e) => {
        const flag = e.target.closest('[data-flag]');
        if (!flag) return;
        state.explosions[Number(flag.closest('[data-explosion]').dataset.explosion)][flag.dataset.flag] = flag.checked;
        updateOutput();
    });
    body.querySelector('#mcu-fw-add').addEventListener('click', () => {
        if (state.explosions.length >= 7) return;
        state.explosions.push({ shape: 'small_ball', colors: ['light_blue'], fades: [], trail: false, twinkle: true });
        renderExplosions();
        updateOutput();
    });
    body.querySelector('#mcu-fw-flight').addEventListener('click', (e) => {
        const btn = e.target.closest('button');
        if (btn) { state.flight = Number(btn.dataset.value); updateOutput(); }
    });
    body.querySelector('[data-cmd-version]').addEventListener('click', (e) => {
        const btn = e.target.closest('button');
        if (btn) { state.version = btn.dataset.value; updateOutput(); }
    });
    renderExplosions();
    updateOutput();
    const preview = mcuStartFireworkPreview(body.querySelector('#mcu-fw-canvas'), () => state);
    body.querySelector('#mcu-fw-fire').addEventListener('click', preview.fire);
    return preview.stop;
}

mcuRegister({
    id: 'designer',
    icon: 'bi-flag-fill',
    name: 'mcu_designer_name',
    desc: 'mcu_designer_desc',
    render(body, state) {
        return mcuTabs(body, state, [
            { id: 'banner', label: 'mcu_tab_banner', icon: 'bi-flag', render: mcuRenderBanner },
            { id: 'firework', label: 'mcu_tab_firework', icon: 'bi-stars', render: mcuRenderFirework }
        ]);
    }
});
