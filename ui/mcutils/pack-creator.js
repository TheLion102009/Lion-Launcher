/**
 * MC Utilities – Resource-Pack-Creator: Items anklicken, Texturen umzeichnen und das Pack
 * direkt in ein Profil installieren (pack.mcmeta passend zur Version des Profils).
 * Der Stand wird lokal gespeichert, damit nichts verloren geht.
 */

const MCU_PACK_STORAGE = 'mcuPackCreator';

function mcuLoadPackProject() {
    try {
        const saved = JSON.parse(localStorage.getItem(MCU_PACK_STORAGE) || '{}');
        return { name: t('mcu_pc_default_name'), description: '', activate: true, edits: {}, ...saved };
    } catch (_e) {
        return { name: t('mcu_pc_default_name'), description: '', activate: true, edits: {} };
    }
}

function mcuStorePackProject(project) {
    try {
        localStorage.setItem(MCU_PACK_STORAGE, JSON.stringify(project));
    } catch (_e) {
        showToast(t('mcu_pc_storage_full'), 'warning', 4000);
    }
}

mcuRegister({
    id: 'pack-creator',
    icon: 'bi-brush',
    name: 'mcu_pc_name',
    desc: 'mcu_pc_desc',
    render(body, state) {
        const project = mcuLoadPackProject();
        state.query = state.query || '';
        body.innerHTML = `
            <div class="mcu-card">
                <div class="mcu-row mcu-wrap">
                    <select id="mcu-pc-profile" class="mcu-input mcu-grow" title="${escapeAttr(t('mcu_pc_profile'))}"></select>
                    <span class="mcu-badge" id="mcu-pc-format"></span>
                </div>
                <div class="mcu-row mcu-wrap">
                    <input type="text" id="mcu-pc-pack-name" class="mcu-input mcu-pc-name-input" maxlength="64" spellcheck="false" placeholder="${escapeAttr(t('mcu_pc_pack_name'))}" title="${escapeAttr(t('mcu_pc_pack_name'))}">
                    <input type="text" id="mcu-pc-pack-desc" class="mcu-input mcu-grow" maxlength="200" placeholder="${escapeAttr(t('mcu_pc_pack_desc_placeholder'))}" title="${escapeAttr(t('mcu_pc_pack_desc'))}">
                </div>
                <div class="mcu-pc-edits" id="mcu-pc-edits"></div>
                <div class="mcu-row mcu-wrap">
                    <label class="mcu-check"><input type="checkbox" id="mcu-pc-activate"> ${escapeHtml(t('mcu_pc_activate'))}</label>
                    <span class="mcu-grow"></span>
                    <button type="button" class="mcu-btn" id="mcu-pc-export"><i class="bi bi-file-earmark-zip"></i> ${escapeHtml(t('mcu_pc_export'))}</button>
                    <button type="button" class="mcu-btn mcu-btn-primary" id="mcu-pc-install"><i class="bi bi-box-arrow-in-down"></i> ${escapeHtml(t('mcu_pc_install'))}</button>
                </div>
            </div>
            <div class="mcu-pc-layout">
                <div class="mcu-card mcu-pc-items">
                    <input type="search" class="mcu-input" id="mcu-pc-search" placeholder="${escapeAttr(t('mcu_items_search'))}" spellcheck="false">
                    <div class="mcu-pc-scroll" id="mcu-pc-scroll"><div id="mcu-pc-grid" class="mcu-item-grid mcu-item-grid-small">${mcuSpinner()}</div></div>
                </div>
                <div class="mcu-card mcu-pc-editor" id="mcu-pc-editor">
                    <div class="mcu-empty-state"><i class="bi bi-hand-index"></i><p>${escapeHtml(t('mcu_pc_pick_item'))}</p></div>
                </div>
            </div>`;

        const profileSelect = body.querySelector('#mcu-pc-profile');
        const formatBadge = body.querySelector('#mcu-pc-format');
        const nameInput = body.querySelector('#mcu-pc-pack-name');
        const descInput = body.querySelector('#mcu-pc-pack-desc');
        const activateInput = body.querySelector('#mcu-pc-activate');
        const gridEl = body.querySelector('#mcu-pc-grid');
        const editorEl = body.querySelector('#mcu-pc-editor');
        const searchInput = body.querySelector('#mcu-pc-search');
        nameInput.value = project.name;
        descInput.value = project.description;
        activateInput.checked = project.activate !== false;
        searchInput.value = state.query;

        let cancelled = false;
        let version = null;
        let items = [];
        let grid = null;
        let editor = null;
        let selectedItem = null;
        let saveTimer = null;
        let loadId = 0;

        const persist = () => {
            project.name = nameInput.value;
            project.description = descInput.value;
            project.activate = activateInput.checked;
            mcuStorePackProject(project);
        };
        // Bearbeitete Texturen als Canvas für Vorschau und Icons
        const restoreOverrides = async () => {
            mcuTextureOverrides.clear();
            await Promise.all(Object.entries(project.edits).map(async ([path, url]) => {
                try {
                    const canvas = mcuCloneToCanvas(await mcuLoadImage(url));
                    canvas.mcuRevision = 1;
                    mcuTextureOverrides.set(path, canvas);
                } catch (_e) { /* defekter Eintrag */ }
            }));
        };
        const flushSave = () => {
            if (!saveTimer) return;
            clearTimeout(saveTimer);
            saveTimer = null;
            for (const [path, canvas] of mcuTextureOverrides) project.edits[path] = canvas.toDataURL('image/png');
            persist();
        };
        const scheduleSave = () => {
            clearTimeout(saveTimer);
            saveTimer = setTimeout(() => {
                saveTimer = 1;
                flushSave();
            }, 400);
        };
        const isEdited = (item) => mcuItemTextures(item).some(path => mcuTextureOverrides.has(path));

        const renderEdits = () => {
            const box = body.querySelector('#mcu-pc-edits');
            const paths = [...mcuTextureOverrides.keys()].sort();
            box.innerHTML = paths.length
                ? `<div class="mcu-label">${escapeHtml(mt('mcu_pc_edited_count', { count: paths.length }))}</div>
                   <div class="mcu-chips">${paths.map(path => `
                        <span class="mcu-pc-edit" data-path="${escapeAttr(path)}" title="${escapeAttr(path)}">
                            <canvas width="16" height="16"></canvas>${escapeHtml(path.split('/').pop())}
                            <button type="button" data-remove-edit="${escapeAttr(path)}" title="${escapeAttr(t('mcu_pc_remove_edit'))}"><i class="bi bi-x"></i></button>
                        </span>`).join('')}</div>`
                : `<p class="mcu-muted">${escapeHtml(t('mcu_pc_no_edits'))}</p>`;
            box.querySelectorAll('.mcu-pc-edit').forEach(chip => {
                const source = mcuTextureOverrides.get(chip.dataset.path);
                const ctx = chip.querySelector('canvas').getContext('2d');
                ctx.imageSmoothingEnabled = false;
                if (source) ctx.drawImage(source, 0, 0, source.width, Math.min(source.height, source.width), 0, 0, 16, 16);
            });
        };

        const openEditor = (item, texturePath = null) => {
            editor?.destroy();
            editor = null;
            selectedItem = item;
            const textures = mcuItemTextures(item);
            const path = textures.includes(texturePath) ? texturePath : textures[0];
            editorEl.innerHTML = `
                <div class="mcu-pc-editor-head">
                    <canvas width="128" height="128" class="mcu-pc-preview"></canvas>
                    <div class="mcu-grow">
                        <h3>${escapeHtml(item.name)}</h3>
                        <p class="mcu-muted mcu-mono">minecraft:${escapeHtml(item.id)}</p>
                        <div class="mcu-label">${escapeHtml(t('mcu_pc_textures'))}</div>
                        <div class="mcu-chips">${textures.map(p => `<button type="button" class="mcu-chip ${p === path ? 'active' : ''}" data-texture="${escapeAttr(p)}">${escapeHtml(p)}</button>`).join('')}</div>
                    </div>
                </div>
                <div id="mcu-pc-pixel"></div>`;
            const preview = editorEl.querySelector('.mcu-pc-preview');
            const drawPreview = () => mcuDrawItem(preview, item, { version, overrides: true });
            editorEl.querySelectorAll('[data-texture]').forEach(btn => btn.addEventListener('click', () => openEditor(item, btn.dataset.texture)));
            mcuEnsureTextures(version, textures).then(() => {
                if (cancelled || selectedItem !== item) return;
                drawPreview();
                const original = mcuTexture(version, path);
                const host = editorEl.querySelector('#mcu-pc-pixel');
                if (!original) {
                    host.innerHTML = `<div class="mcu-error">${escapeHtml(mt('mcu_pc_texture_missing', { path }))}</div>`;
                    return;
                }
                let working = mcuTextureOverrides.get(path);
                if (!working) {
                    working = mcuCloneToCanvas(original);
                    working.mcuRevision = 0;
                }
                editor = mcuPixelEditor(host, {
                    canvas: working,
                    original,
                    onChange: () => {
                        const isNew = !mcuTextureOverrides.has(path);
                        working.mcuRevision = (working.mcuRevision || 0) + 1;
                        mcuTextureOverrides.set(path, working);
                        drawPreview();
                        grid?.redraw(item);
                        grid?.mark(item, true);
                        if (isNew) renderEdits();
                        else body.querySelectorAll(`.mcu-pc-edit[data-path="${CSS.escape(path)}"] canvas`).forEach(c => {
                            const ctx = c.getContext('2d');
                            ctx.clearRect(0, 0, 16, 16);
                            ctx.drawImage(working, 0, 0, working.width, Math.min(working.height, working.width), 0, 0, 16, 16);
                        });
                        scheduleSave();
                    }
                });
            });
        };

        const removeEdit = (path) => {
            mcuTextureOverrides.delete(path);
            delete project.edits[path];
            persist();
            renderEdits();
            if (grid) {
                items.filter(item => mcuItemTextures(item).includes(path)).forEach(item => {
                    grid.redraw(item);
                    grid.mark(item, isEdited(item));
                });
            }
            if (selectedItem && mcuItemTextures(selectedItem).includes(path)) openEditor(selectedItem, path);
        };
        body.querySelector('#mcu-pc-edits').addEventListener('click', (e) => {
            const remove = e.target.closest('[data-remove-edit]');
            if (remove) {
                removeEdit(remove.dataset.removeEdit);
                return;
            }
            const chip = e.target.closest('.mcu-pc-edit');
            if (!chip) return;
            const item = items.find(i => mcuItemTextures(i).includes(chip.dataset.path));
            if (item) openEditor(item, chip.dataset.path);
        });

        const loadVersion = async () => {
            const id = ++loadId;
            const profileId = profileSelect.value;
            project.profileId = profileId;
            persist();
            formatBadge.textContent = t('mcu_loading');
            gridEl.innerHTML = mcuSpinner(t('mcu_pc_loading_version'));
            editorEl.innerHTML = `<div class="mcu-empty-state"><i class="bi bi-hand-index"></i><p>${escapeHtml(t('mcu_pc_pick_item'))}</p></div>`;
            editor?.destroy();
            editor = null;
            grid?.destroy();
            grid = null;
            try {
                const target = await invoke('mcutils_pack_target', { profileId });
                if (cancelled || id !== loadId) return;
                version = target.version;
                const minor = target.format.minor ? `.${target.format.minor}` : '';
                formatBadge.textContent = mt('mcu_pc_format', { version, format: `${target.format.major}${minor}` });
                items = await mcuLoadCatalog(version);
                if (cancelled || id !== loadId) return;
                grid = mcuItemGrid(gridEl, items, {
                    version,
                    overrides: true,
                    marked: isEdited,
                    root: body.querySelector('#mcu-pc-scroll'),
                    onSelect: (item) => openEditor(item)
                });
                grid.setFilter(state.query);
            } catch (error) {
                if (cancelled || id !== loadId) return;
                formatBadge.textContent = '–';
                gridEl.innerHTML = `<div class="mcu-error">${escapeHtml(String(error))}</div>`;
            }
        };

        const packSpec = () => {
            flushSave();
            const textures = Object.entries(project.edits).map(([path, png]) => ({ path, png }));
            // Pack-Icon: erstes bearbeitetes Item, wie im Inventar gezeichnet
            let icon = null;
            const firstPath = textures[0]?.path;
            const item = firstPath && items.find(i => mcuItemTextures(i).includes(firstPath));
            if (item) {
                const canvas = document.createElement('canvas');
                canvas.width = 128;
                canvas.height = 128;
                if (mcuDrawItem(canvas, item, { version, overrides: true })) icon = canvas.toDataURL('image/png');
            }
            return { name: nameInput.value.trim() || t('mcu_pc_default_name'), description: descInput.value.trim(), icon, textures };
        };
        const withBusy = async (button, action) => {
            if (!Object.keys(project.edits).length && !mcuTextureOverrides.size) {
                showToast(t('mcu_pc_nothing_to_save'), 'warning', 3000);
                return;
            }
            const original = button.innerHTML;
            button.disabled = true;
            button.innerHTML = `<span class="mcu-btn-spinner"></span> ${escapeHtml(t('mcu_working'))}`;
            try {
                await action();
            } catch (error) {
                showToast(String(error), 'error', 5000);
            } finally {
                button.disabled = false;
                button.innerHTML = original;
            }
        };
        body.querySelector('#mcu-pc-install').addEventListener('click', (e) => withBusy(e.currentTarget, async () => {
            const result = await invoke('mcutils_install_pack', { profileId: profileSelect.value, pack: packSpec(), activate: activateInput.checked });
            const key = result.activated ? 'mcu_pc_installed_active' : 'mcu_pc_installed';
            showToast(mt(key, { file: result.file_name }), 'success', 5000);
        }));
        body.querySelector('#mcu-pc-export').addEventListener('click', (e) => withBusy(e.currentTarget, async () => {
            if (!version) return;
            const path = await invoke('mcutils_export_pack', { version, pack: packSpec() });
            if (path) showToast(mt('mcu_saved_to', { path }), 'success', 4000);
        }));
        nameInput.addEventListener('input', persist);
        descInput.addEventListener('input', persist);
        activateInput.addEventListener('change', persist);
        searchInput.addEventListener('input', () => {
            state.query = searchInput.value;
            grid?.setFilter(state.query);
        });
        profileSelect.addEventListener('change', loadVersion);

        (async () => {
            const profiles = await mcuJavaProfiles();
            await restoreOverrides();
            if (cancelled) return;
            renderEdits();
            if (!profiles.length) {
                gridEl.innerHTML = `<div class="mcu-error">${escapeHtml(t('mcu_no_profiles'))}</div>`;
                formatBadge.textContent = '–';
                return;
            }
            const selected = profiles.some(p => p.id === project.profileId) ? project.profileId : profiles[0].id;
            profileSelect.innerHTML = mcuProfileOptions(profiles, selected);
            loadVersion();
        })();

        return () => {
            cancelled = true;
            flushSave();
            editor?.destroy();
            grid?.destroy();
        };
    }
});
