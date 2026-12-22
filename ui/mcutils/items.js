/**
 * MC Utilities – Item-IDs: alle Items und Blöcke der neuesten Version mit ID und /give.
 */

mcuRegister({
    id: 'items',
    icon: 'bi-grid-3x3',
    name: 'mcu_items_name',
    desc: 'mcu_items_desc',
    render(body, state) {
        state.query = state.query || '';
        body.innerHTML = `
            <div class="mcu-card mcu-sticky">
                <div class="mcu-row">
                    <input type="search" class="mcu-input mcu-grow" id="mcu-items-search" placeholder="${escapeAttr(t('mcu_items_search'))}" spellcheck="false">
                    <span class="mcu-muted" id="mcu-items-count"></span>
                </div>
                <div id="mcu-items-detail" class="mcu-item-detail mcu-muted">${escapeHtml(t('mcu_items_hint'))}</div>
            </div>
            <div id="mcu-items-grid" class="mcu-item-grid">${mcuSpinner(t('mcu_items_loading'))}</div>`;
        const search = body.querySelector('#mcu-items-search');
        const gridEl = body.querySelector('#mcu-items-grid');
        const detail = body.querySelector('#mcu-items-detail');
        const count = body.querySelector('#mcu-items-count');
        search.value = state.query;
        let grid = null;
        let items = [];
        let cancelled = false;

        const showDetail = (item) => {
            detail.classList.remove('mcu-muted');
            const give = `/give @p minecraft:${item.id}`;
            detail.innerHTML = `
                <canvas width="64" height="64" class="mcu-item-detail-icon"></canvas>
                <div class="mcu-grow">
                    <strong>${escapeHtml(item.name)}</strong>
                    ${item.english !== item.name ? `<small class="mcu-muted"> · ${escapeHtml(item.english)}</small>` : ''}
                    <div class="mcu-chips">
                        <button type="button" class="mcu-code-chip" data-copy-text="minecraft:${item.id}">minecraft:${item.id}</button>
                        <button type="button" class="mcu-code-chip" data-copy-text="${give}">${give}</button>
                        <button type="button" class="mcu-code-chip" data-copy-text="${give} 64">${give} 64</button>
                    </div>
                </div>`;
            mcuEnsureTextures(null, mcuItemTextures(item)).then(() => {
                const canvas = detail.querySelector('canvas');
                if (canvas && !cancelled) mcuDrawItem(canvas, item);
            });
        };
        const applyFilter = () => {
            if (!grid) return;
            count.textContent = mt('mcu_items_count', { visible: grid.setFilter(state.query), total: items.length });
        };
        search.addEventListener('input', () => { state.query = search.value; applyFilter(); });

        mcuLoadCatalog().then(list => {
            if (cancelled) return;
            items = list;
            grid = mcuItemGrid(gridEl, items, { onSelect: showDetail });
            applyFilter();
        }).catch(error => {
            if (!cancelled) gridEl.innerHTML = `<div class="mcu-error">${escapeHtml(mt('mcu_items_failed', { error }))}</div>`;
        });
        return () => { cancelled = true; grid?.destroy(); };
    }
});
