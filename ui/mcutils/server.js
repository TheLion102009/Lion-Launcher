/**
 * MC Utilities – Server: Status abfragen, RAM schätzen, Server-Icon erstellen.
 */

function mcuMotdLines(data) {
    const raw = Array.isArray(data?.motd?.raw) ? data.motd.raw : [];
    if (raw.length) return raw.map(line => mcuSegmentsHtml(mcuParseLegacy(String(line), '§'), '#AAAAAA'));
    const clean = Array.isArray(data?.motd?.clean) ? data.motd.clean : [];
    return clean.map(line => `<span style="color:#AAAAAA">${escapeHtml(String(line))}</span>`);
}

function mcuServerInfoHtml(address, data, edition) {
    if (!data || !data.online) {
        const reason = data?.debug?.error ? Object.values(data.debug.error).filter(v => typeof v === 'string').join(' · ') : '';
        return `
            <div class="mcu-card mcu-server-offline">
                <i class="bi bi-wifi-off"></i>
                <div>
                    <strong>${escapeHtml(mt('mcu_srv_offline', { address }))}</strong>
                    <p class="mcu-muted">${escapeHtml(reason || t('mcu_srv_offline_hint'))}</p>
                </div>
            </div>`;
    }
    const icon = typeof data.icon === 'string' && data.icon.startsWith('data:image/png;base64,') ? data.icon : null;
    const online = Number(data.players?.online) || 0;
    const max = Number(data.players?.max) || 0;
    const versionHtml = mcuSegmentsHtml(mcuParseLegacy(String(data.protocol?.name || data.version || '–'), '§'), '#AAAAAA');
    const yes = t('mcu_yes');
    const no = t('mcu_no');
    const rows = [
        [t('mcu_srv_address'), `${escapeHtml(data.ip || '–')}:${escapeHtml(String(data.port ?? ''))}`],
        [t('mcu_srv_hostname'), escapeHtml(data.hostname || address)],
        [t('mcu_srv_version'), escapeHtml(String(data.version || '–'))],
        [t('mcu_srv_protocol'), data.protocol?.version != null ? escapeHtml(String(data.protocol.version)) : '–'],
        [t('mcu_srv_software'), escapeHtml(String(data.software || (edition === 'bedrock' ? 'Bedrock' : '–')))],
        [t('mcu_srv_players'), `${online} / ${max}`],
        [t('mcu_srv_srv'), data.debug?.srv ? yes : no],
        [t('mcu_srv_query'), data.debug?.query ? yes : no]
    ];
    if (edition === 'bedrock') {
        if (data.gamemode) rows.push([t('mcu_srv_gamemode'), escapeHtml(String(data.gamemode))]);
        if (data.map?.clean) rows.push([t('mcu_srv_world'), escapeHtml(String(data.map.clean))]);
    }
    if (data.eula_blocked) rows.push(['EULA', `<span class="mcu-bad">${escapeHtml(t('mcu_srv_eula_blocked'))}</span>`]);

    const players = Array.isArray(data.players?.list) ? data.players.list : [];
    const plugins = Array.isArray(data.plugins) ? data.plugins : [];
    const mods = Array.isArray(data.mods) ? data.mods : [];
    const listHtml = (list) => list.slice(0, 200).map(item => {
        const name = escapeHtml(String(item.name ?? item));
        const version = item.version ? ` <small>${escapeHtml(String(item.version))}</small>` : '';
        return `<span class="mcu-tag">${name}${version}</span>`;
    }).join('');

    return `
        <div class="mcu-server-entry">
            <div class="mcu-server-icon">${icon ? `<img src="${icon}" alt="">` : '<i class="bi bi-hdd-network"></i>'}</div>
            <div class="mcu-server-main">
                <div class="mcu-server-top">
                    <span class="mcu-server-name">${escapeHtml(address)}</span>
                    <span class="mcu-server-players">${online}<span>/</span>${max} <i class="bi bi-reception-4"></i></span>
                </div>
                <div class="mcu-mc-text mcu-motd">${mcuMotdLines(data).join('<br>')}</div>
                <div class="mcu-mc-text mcu-server-version">${versionHtml}</div>
            </div>
        </div>
        <div class="mcu-card">
            <div class="mcu-kv">${rows.map(([k, v]) => `<div><span>${escapeHtml(k)}</span><strong>${v}</strong></div>`).join('')}</div>
            <div class="mcu-row mcu-row-end">
                <button type="button" class="mcu-btn" data-copy-text="${escapeAttr(address)}"><i class="bi bi-clipboard"></i> ${escapeHtml(t('mcu_srv_copy_address'))}</button>
            </div>
        </div>
        ${players.length ? `<div class="mcu-card"><h4>${escapeHtml(t('mcu_srv_player_list'))}</h4><div class="mcu-tags">${listHtml(players)}</div></div>` : ''}
        ${plugins.length ? `<div class="mcu-card"><h4>${escapeHtml(t('mcu_srv_plugins'))} (${plugins.length})</h4><div class="mcu-tags">${listHtml(plugins)}</div></div>` : ''}
        ${mods.length ? `<div class="mcu-card"><h4>${escapeHtml(t('mcu_srv_mods'))} (${mods.length})</h4><div class="mcu-tags">${listHtml(mods)}</div></div>` : ''}`;
}

function mcuRenderServerStatus(body, state) {
    state.address = state.address || 'mc.lion-craft.net';
    state.edition = state.edition || 'java';
    body.innerHTML = `
        <div class="mcu-card">
            <div class="mcu-row mcu-wrap">
                <input type="text" class="mcu-input mcu-grow" id="mcu-si-address" placeholder="${escapeAttr(t('mcu_srv_placeholder'))}" spellcheck="false">
                <div class="mcu-segmented" id="mcu-si-edition">
                    <button type="button" data-value="java">Java</button>
                    <button type="button" data-value="bedrock">Bedrock</button>
                </div>
                <button type="button" class="mcu-btn mcu-btn-primary" id="mcu-si-go"><i class="bi bi-search"></i> ${escapeHtml(t('mcu_srv_query_btn'))}</button>
            </div>
            <div class="mcu-chips">
                <span class="mcu-muted">${escapeHtml(t('mcu_srv_quick'))}</span>
                ${[['LionCraft', 'mc.lion-craft.net'], ['Hypixel', 'hypixel.net'], ['CubeCraft', 'play.cubecraft.net'], ['GommeHD', 'gommehd.net']]
                    .map(([label, address]) => `<button type="button" class="mcu-chip" data-address="${address}">${label}</button>`).join('')}
            </div>
        </div>
        <div id="mcu-si-result"></div>`;
    const input = body.querySelector('#mcu-si-address');
    const result = body.querySelector('#mcu-si-result');
    const edition = body.querySelector('#mcu-si-edition');
    input.value = state.address;
    const syncEdition = () => edition.querySelectorAll('button').forEach(b => b.classList.toggle('active', b.dataset.value === state.edition));
    syncEdition();
    edition.addEventListener('click', (e) => {
        const btn = e.target.closest('button');
        if (!btn) return;
        state.edition = btn.dataset.value;
        syncEdition();
    });

    let stopObf = null;
    let requestId = 0;
    const query = async () => {
        const address = input.value.trim();
        if (!address) return;
        state.address = address;
        const id = ++requestId;
        result.innerHTML = mcuSpinner(t('mcu_srv_querying'));
        try {
            const data = await invoke('mcutils_server_info', { address, bedrock: state.edition === 'bedrock' });
            if (id !== requestId) return;
            stopObf?.();
            result.innerHTML = mcuServerInfoHtml(address, data, state.edition);
            stopObf = mcuAnimateObfuscated(result);
        } catch (error) {
            if (id !== requestId) return;
            result.innerHTML = `<div class="mcu-error">${escapeHtml(String(error))}</div>`;
        }
    };
    body.querySelector('#mcu-si-go').addEventListener('click', query);
    input.addEventListener('keydown', (e) => { if (e.key === 'Enter') query(); });
    body.querySelectorAll('[data-address]').forEach(chip => chip.addEventListener('click', () => {
        input.value = chip.dataset.address;
        state.edition = 'java';
        syncEdition();
        query();
    }));
    if (state.autoQueried !== state.address) {
        state.autoQueried = state.address;
        query();
    }
    return () => { requestId++; stopObf?.(); };
}

const MCU_RAM_TYPES = [
    { id: 'vanilla', label: 'Vanilla', addons: null, base: 1.0, player: 0.1, addon: 0 },
    { id: 'paper', label: 'Paper / Spigot / Purpur', addons: 'mcu_ram_plugins', base: 1.0, player: 0.075, addon: 0.03 },
    { id: 'fabric', label: 'Fabric / Quilt', addons: 'mcu_ram_mods', base: 2.0, player: 0.12, addon: 0.03 },
    { id: 'forge', label: 'Forge / NeoForge', addons: 'mcu_ram_mods', base: 3.0, player: 0.15, addon: 0.04 }
];

function mcuEstimateRam(state) {
    const type = MCU_RAM_TYPES.find(t => t.id === state.type) || MCU_RAM_TYPES[1];
    const viewFactor = Math.max(0.6, 1 + (state.view - 10) * 0.06);
    const base = type.base;
    const players = state.players * type.player * viewFactor;
    const addons = type.addons ? state.addons * type.addon : 0;
    const total = base + players + addons;
    return {
        type, base, players, addons,
        recommended: Math.max(2, Math.ceil(total * 2) / 2),
        minimum: Math.max(1, Math.floor(total * 0.75 * 2) / 2)
    };
}

function mcuRenderRam(body, state) {
    Object.assign(state, { type: state.type || 'paper', players: state.players ?? 10, addons: state.addons ?? 15, view: state.view ?? 10 });
    body.innerHTML = `
        <div class="mcu-card">
            <div class="mcu-chips">
                ${MCU_RAM_TYPES.map(type => `<button type="button" class="mcu-chip" data-type="${type.id}">${escapeHtml(type.label)}</button>`).join('')}
            </div>
            <div class="mcu-form-grid">
                <label class="mcu-label" for="mcu-ram-players">${escapeHtml(t('mcu_ram_players'))}</label>
                <div class="mcu-row"><input type="range" id="mcu-ram-players" min="1" max="200" class="mcu-grow"><strong class="mcu-value" id="mcu-ram-players-label"></strong></div>
                <label class="mcu-label" for="mcu-ram-addons" id="mcu-ram-addons-title"></label>
                <div class="mcu-row" id="mcu-ram-addons-row"><input type="range" id="mcu-ram-addons" min="0" max="400" class="mcu-grow"><strong class="mcu-value" id="mcu-ram-addons-label"></strong></div>
                <label class="mcu-label" for="mcu-ram-view">${escapeHtml(t('mcu_ram_view'))}</label>
                <div class="mcu-row"><input type="range" id="mcu-ram-view" min="2" max="32" class="mcu-grow"><strong class="mcu-value" id="mcu-ram-view-label"></strong></div>
            </div>
        </div>
        <div class="mcu-card mcu-ram-result">
            <div class="mcu-ram-big"><span id="mcu-ram-value"></span><small>${escapeHtml(t('mcu_ram_recommended'))}</small></div>
            <div class="mcu-ram-details">
                <div class="mcu-ram-bar" id="mcu-ram-bar"></div>
                <div class="mcu-ram-legend" id="mcu-ram-legend"></div>
                <p class="mcu-muted" id="mcu-ram-min"></p>
            </div>
        </div>
        <p class="mcu-muted">${escapeHtml(t('mcu_ram_tips'))}</p>`;
    const colors = { base: '#6c8cff', players: '#ffb347', addons: '#4fd28b' };
    const update = () => {
        const r = mcuEstimateRam(state);
        body.querySelectorAll('[data-type]').forEach(b => b.classList.toggle('active', b.dataset.type === state.type));
        body.querySelector('#mcu-ram-players-label').textContent = state.players;
        body.querySelector('#mcu-ram-addons-label').textContent = state.addons;
        body.querySelector('#mcu-ram-view-label').textContent = state.view;
        const addonTitle = body.querySelector('#mcu-ram-addons-title');
        addonTitle.textContent = r.type.addons ? t(r.type.addons) : '';
        addonTitle.style.display = r.type.addons ? '' : 'none';
        body.querySelector('#mcu-ram-addons-row').style.display = r.type.addons ? '' : 'none';
        body.querySelector('#mcu-ram-value').textContent = `${mcuNumber(r.recommended, 1)} GB`;
        const parts = [[t('mcu_ram_base'), r.base, colors.base], [t('mcu_ram_players_view'), r.players, colors.players]];
        if (r.type.addons) parts.push([t(r.type.addons), r.addons, colors.addons]);
        body.querySelector('#mcu-ram-bar').innerHTML = parts.map(([, v, c]) => `<span style="flex:${Math.max(v, 0.01)};background:${c}"></span>`).join('');
        body.querySelector('#mcu-ram-legend').innerHTML = parts.map(([label, v, c]) => `<span><i style="background:${c}"></i>${escapeHtml(label)}: ${mcuNumber(v, 1)} GB</span>`).join('');
        body.querySelector('#mcu-ram-min').textContent = mt('mcu_ram_minimum', { gb: mcuNumber(r.minimum, 1) });
    };
    body.querySelectorAll('[data-type]').forEach(b => b.addEventListener('click', () => { state.type = b.dataset.type; update(); }));
    for (const key of ['players', 'addons', 'view']) {
        const input = body.querySelector(`#mcu-ram-${key}`);
        input.value = state[key];
        input.addEventListener('input', () => { state[key] = Number(input.value); update(); });
    }
    update();
}

function mcuRenderServerIcon(body, state) {
    state.zoom = state.zoom || 1;
    state.offsetX = state.offsetX || 0;
    state.offsetY = state.offsetY || 0;
    state.smooth = state.smooth ?? true;
    body.innerHTML = `
        <div class="mcu-icon-layout">
            <div class="mcu-card mcu-center">
                <div class="mcu-dropzone" id="mcu-ic-drop">
                    <canvas id="mcu-ic-crop" width="256" height="256"></canvas>
                    <div class="mcu-dropzone-hint" id="mcu-ic-hint"><i class="bi bi-cloud-arrow-up"></i><span>${escapeHtml(t('mcu_icon_drop'))}</span></div>
                </div>
                <input type="file" id="mcu-ic-file" accept="image/*" hidden>
                <div class="mcu-row">
                    <button type="button" class="mcu-btn" id="mcu-ic-pick"><i class="bi bi-folder2-open"></i> ${escapeHtml(t('mcu_icon_pick'))}</button>
                    <label class="mcu-label" for="mcu-ic-zoom">Zoom</label>
                    <input type="range" id="mcu-ic-zoom" min="1" max="5" step="0.05" class="mcu-grow">
                </div>
                <p class="mcu-muted">${escapeHtml(t('mcu_icon_drag_hint'))}</p>
            </div>
            <div class="mcu-card">
                <h4>${escapeHtml(t('mcu_preview'))}</h4>
                <div class="mcu-server-entry">
                    <div class="mcu-server-icon"><canvas id="mcu-ic-out" width="64" height="64"></canvas></div>
                    <div class="mcu-server-main">
                        <div class="mcu-server-top"><span class="mcu-server-name">${escapeHtml(t('mcu_icon_my_server'))}</span><span class="mcu-server-players">12<span>/</span>50 <i class="bi bi-reception-4"></i></span></div>
                        <div class="mcu-mc-text mcu-motd"><span style="color:#AAAAAA">A Minecraft Server</span></div>
                    </div>
                </div>
                <label class="mcu-check"><input type="checkbox" id="mcu-ic-smooth"> ${escapeHtml(t('mcu_icon_smooth'))}</label>
                <div class="mcu-row">
                    <button type="button" class="mcu-btn mcu-btn-primary" id="mcu-ic-save" disabled><i class="bi bi-download"></i> ${escapeHtml(t('mcu_icon_save'))}</button>
                </div>
                <p class="mcu-muted">${escapeHtml(t('mcu_icon_where'))}</p>
            </div>
        </div>`;
    const crop = body.querySelector('#mcu-ic-crop');
    const out = body.querySelector('#mcu-ic-out');
    const zoom = body.querySelector('#mcu-ic-zoom');
    const drop = body.querySelector('#mcu-ic-drop');
    const fileInput = body.querySelector('#mcu-ic-file');
    const smooth = body.querySelector('#mcu-ic-smooth');
    const saveBtn = body.querySelector('#mcu-ic-save');
    let img = null;
    smooth.checked = state.smooth;
    zoom.value = state.zoom;

    const drawInto = (ctx, size, smoothing) => {
        ctx.clearRect(0, 0, size, size);
        if (!img) return;
        const scale = Math.max(256 / img.width, 256 / img.height) * state.zoom * (size / 256);
        const w = img.width * scale;
        const h = img.height * scale;
        ctx.imageSmoothingEnabled = smoothing;
        ctx.imageSmoothingQuality = 'high';
        ctx.drawImage(img, size / 2 - w / 2 + state.offsetX * size / 256, size / 2 - h / 2 + state.offsetY * size / 256, w, h);
    };
    const render = () => {
        body.querySelector('#mcu-ic-hint').style.display = img ? 'none' : '';
        saveBtn.disabled = !img;
        drawInto(crop.getContext('2d'), 256, true);
        drawInto(out.getContext('2d'), 64, state.smooth);
    };
    const clampOffset = () => {
        if (!img) return;
        const scale = Math.max(256 / img.width, 256 / img.height) * state.zoom;
        const maxX = Math.max(0, (img.width * scale - 256) / 2);
        const maxY = Math.max(0, (img.height * scale - 256) / 2);
        state.offsetX = mcuClamp(state.offsetX, -maxX, maxX);
        state.offsetY = mcuClamp(state.offsetY, -maxY, maxY);
    };
    const loadFile = async (file) => {
        if (!file || !file.type.startsWith('image/')) {
            showToast(t('mcu_icon_not_image'), 'warning', 2500);
            return;
        }
        try {
            state.src = await mcuReadFile(file);
            state.zoom = 1;
            state.offsetX = 0;
            state.offsetY = 0;
            zoom.value = 1;
            img = await mcuLoadImage(state.src);
            render();
        } catch (_e) {
            showToast(t('mcu_icon_not_image'), 'error', 3000);
        }
    };
    body.querySelector('#mcu-ic-pick').addEventListener('click', () => fileInput.click());
    fileInput.addEventListener('change', () => loadFile(fileInput.files[0]));
    drop.addEventListener('dragover', (e) => { e.preventDefault(); drop.classList.add('dragover'); });
    drop.addEventListener('dragleave', () => drop.classList.remove('dragover'));
    drop.addEventListener('drop', (e) => {
        e.preventDefault();
        drop.classList.remove('dragover');
        loadFile(e.dataTransfer.files[0]);
    });
    drop.addEventListener('click', () => { if (!img) fileInput.click(); });
    zoom.addEventListener('input', () => { state.zoom = Number(zoom.value); clampOffset(); render(); });
    crop.addEventListener('wheel', (e) => {
        if (!img) return;
        e.preventDefault();
        state.zoom = mcuClamp(state.zoom * (e.deltaY < 0 ? 1.08 : 1 / 1.08), 1, 5);
        zoom.value = state.zoom;
        clampOffset();
        render();
    }, { passive: false });
    let drag = null;
    crop.addEventListener('pointerdown', (e) => {
        if (!img) return;
        drag = { x: e.clientX, y: e.clientY, ox: state.offsetX, oy: state.offsetY };
        crop.setPointerCapture(e.pointerId);
    });
    crop.addEventListener('pointermove', (e) => {
        if (!drag) return;
        const factor = 256 / crop.getBoundingClientRect().width;
        state.offsetX = drag.ox + (e.clientX - drag.x) * factor;
        state.offsetY = drag.oy + (e.clientY - drag.y) * factor;
        clampOffset();
        render();
    });
    crop.addEventListener('pointerup', () => { drag = null; });
    smooth.addEventListener('change', () => { state.smooth = smooth.checked; render(); });
    saveBtn.addEventListener('click', () => {
        const canvas = document.createElement('canvas');
        canvas.width = 64;
        canvas.height = 64;
        drawInto(canvas.getContext('2d'), 64, state.smooth);
        mcuSave('server-icon.png', { dataUrl: canvas.toDataURL('image/png') });
    });
    if (state.src) mcuLoadImage(state.src).then(loaded => { img = loaded; render(); }).catch(() => {});
    render();
}

mcuRegister({
    id: 'server',
    icon: 'bi-hdd-network',
    name: 'mcu_server_name',
    desc: 'mcu_server_desc',
    render(body, state) {
        return mcuTabs(body, state, [
            { id: 'status', label: 'mcu_tab_status', icon: 'bi-broadcast', render: mcuRenderServerStatus },
            { id: 'ram', label: 'mcu_tab_ram', icon: 'bi-memory', render: mcuRenderRam },
            { id: 'icon', label: 'mcu_tab_icon', icon: 'bi-image', render: mcuRenderServerIcon }
        ]);
    }
});
