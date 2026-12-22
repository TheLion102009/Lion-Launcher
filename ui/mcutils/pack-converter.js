/**
 * MC Utilities – Pack-Konverter: stellt ein Resource Pack auf die Version eines Profils um
 * (pack.mcmeta, Ordner/Dateinamen seit 1.13, Verweise in Modellen) und meldet, was die
 * Zielversion nicht kennt.
 */

mcuRegister({
    id: 'pack-converter',
    icon: 'bi-arrow-repeat',
    name: 'mcu_conv_name',
    desc: 'mcu_conv_desc',
    render(body, state) {
        state.install = state.install ?? true;
        state.activate = state.activate ?? true;
        body.innerHTML = `
            <div class="mcu-card">
                <div class="mcu-step"><span>1</span>${escapeHtml(t('mcu_conv_step_source'))}</div>
                <div class="mcu-row mcu-wrap">
                    <button type="button" class="mcu-btn" id="mcu-conv-zip"><i class="bi bi-file-earmark-zip"></i> ${escapeHtml(t('mcu_conv_pick_zip'))}</button>
                    <button type="button" class="mcu-btn" id="mcu-conv-folder"><i class="bi bi-folder2-open"></i> ${escapeHtml(t('mcu_conv_pick_folder'))}</button>
                    <span class="mcu-muted mcu-mono mcu-grow mcu-ellipsis" id="mcu-conv-source"></span>
                </div>
                <div class="mcu-step"><span>2</span>${escapeHtml(t('mcu_conv_step_target'))}</div>
                <select id="mcu-conv-profile" class="mcu-input"></select>
                <div class="mcu-checks">
                    <label><input type="checkbox" id="mcu-conv-install"> ${escapeHtml(t('mcu_conv_install'))}</label>
                    <label><input type="checkbox" id="mcu-conv-activate"> ${escapeHtml(t('mcu_pc_activate'))}</label>
                </div>
                <div class="mcu-row mcu-row-end">
                    <button type="button" class="mcu-btn mcu-btn-primary" id="mcu-conv-go" disabled><i class="bi bi-arrow-repeat"></i> ${escapeHtml(t('mcu_conv_go'))}</button>
                </div>
            </div>
            <div id="mcu-conv-result"></div>
            <div class="mcu-card mcu-tip">
                <i class="bi bi-info-circle"></i>
                <div><p class="mcu-muted">${escapeHtml(t('mcu_conv_info'))}</p></div>
            </div>`;
        const sourceLabel = body.querySelector('#mcu-conv-source');
        const profileSelect = body.querySelector('#mcu-conv-profile');
        const installInput = body.querySelector('#mcu-conv-install');
        const activateInput = body.querySelector('#mcu-conv-activate');
        const goButton = body.querySelector('#mcu-conv-go');
        const result = body.querySelector('#mcu-conv-result');
        installInput.checked = state.install;
        activateInput.checked = state.activate;
        let cancelled = false;

        const sync = () => {
            sourceLabel.textContent = state.source || t('mcu_conv_no_source');
            sourceLabel.title = state.source || '';
            activateInput.disabled = !installInput.checked;
            goButton.disabled = !state.source || !profileSelect.value;
            goButton.innerHTML = `<i class="bi bi-arrow-repeat"></i> ${escapeHtml(t(installInput.checked ? 'mcu_conv_go' : 'mcu_conv_go_save'))}`;
        };
        const pick = async (folder) => {
            try {
                const path = await invoke('mcutils_pick_pack', { folder });
                if (path) state.source = path;
                sync();
            } catch (error) {
                showToast(String(error), 'error', 4000);
            }
        };
        body.querySelector('#mcu-conv-zip').addEventListener('click', () => pick(false));
        body.querySelector('#mcu-conv-folder').addEventListener('click', () => pick(true));
        installInput.addEventListener('change', () => { state.install = installInput.checked; sync(); });
        activateInput.addEventListener('change', () => { state.activate = activateInput.checked; });
        profileSelect.addEventListener('change', () => { state.profileId = profileSelect.value; sync(); });

        const showReport = (report) => {
            const formatText = (f) => (f ? `${f.major}${f.minor ? `.${f.minor}` : ''}` : '?');
            const unknown = report.unknown_textures || [];
            result.innerHTML = `
                <div class="mcu-card">
                    <h4><i class="bi bi-check-circle mcu-good"></i> ${escapeHtml(t('mcu_conv_done'))}</h4>
                    <div class="mcu-kv">
                        <div><span>${escapeHtml(t('mcu_conv_format'))}</span><strong>${escapeHtml(String(report.source_format ?? '?'))} → ${escapeHtml(formatText(report.target_format))}</strong></div>
                        <div><span>${escapeHtml(t('mcu_conv_target'))}</span><strong>Minecraft ${escapeHtml(report.target_version)}</strong></div>
                        <div><span>${escapeHtml(t('mcu_conv_files'))}</span><strong>${report.files}</strong></div>
                        <div><span>${escapeHtml(t('mcu_conv_renamed'))}</span><strong>${report.renamed}</strong></div>
                    </div>
                    <p class="mcu-muted mcu-mono mcu-ellipsis" title="${escapeAttr(report.output)}">${escapeHtml(report.output)}</p>
                    ${report.activated ? `<p class="mcu-muted">${escapeHtml(t('mcu_conv_activated'))}</p>` : ''}
                    ${unknown.length ? `
                        <details class="mcu-details">
                            <summary>${escapeHtml(mt('mcu_conv_unknown', { count: unknown.length }))}</summary>
                            <p class="mcu-muted">${escapeHtml(t('mcu_conv_unknown_hint'))}</p>
                            <div class="mcu-tags">${unknown.map(path => `<span class="mcu-tag mcu-mono">${escapeHtml(path)}</span>`).join('')}</div>
                        </details>` : `<p class="mcu-muted">${escapeHtml(t('mcu_conv_all_known'))}</p>`}
                </div>`;
        };

        goButton.addEventListener('click', async () => {
            if (!state.source || !profileSelect.value) return;
            const original = goButton.innerHTML;
            goButton.disabled = true;
            goButton.innerHTML = `<span class="mcu-btn-spinner"></span> ${escapeHtml(t('mcu_working'))}`;
            result.innerHTML = '';
            try {
                const report = await invoke('mcutils_convert_pack', {
                    source: state.source,
                    profileId: profileSelect.value,
                    install: installInput.checked,
                    activate: installInput.checked && activateInput.checked
                });
                if (cancelled) return;
                if (report) showReport(report);
            } catch (error) {
                if (!cancelled) result.innerHTML = `<div class="mcu-error">${escapeHtml(String(error))}</div>`;
            } finally {
                if (!cancelled) {
                    goButton.innerHTML = original;
                    sync();
                }
            }
        });

        mcuJavaProfiles().then(profiles => {
            if (cancelled) return;
            if (!profiles.length) {
                result.innerHTML = `<div class="mcu-error">${escapeHtml(t('mcu_no_profiles'))}</div>`;
                return;
            }
            const selected = profiles.some(p => p.id === state.profileId) ? state.profileId : profiles[0].id;
            profileSelect.innerHTML = mcuProfileOptions(profiles, selected);
            state.profileId = profileSelect.value;
            sync();
        });
        sync();
        return () => { cancelled = true; };
    }
});
