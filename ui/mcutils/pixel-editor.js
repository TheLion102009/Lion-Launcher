/**
 * MC Utilities – Pixel-Editor für Texturen.
 *
 * Bearbeitet ein Canvas direkt (Stift, Radierer, Füllen, Pipette, Spiegeln, Raster,
 * Rückgängig/Wiederholen). Rechtsklick nimmt eine Farbe auf.
 *
 *   const editor = mcuPixelEditor(container, { canvas, original, onChange });
 *   editor.destroy();
 */

function mcuPixelEditor(container, { canvas, original = null, onChange = () => {} }) {
    const width = canvas.width;
    const height = canvas.height;
    const ctx = canvas.getContext('2d', { willReadFrequently: true });
    const state = {
        tool: 'pencil',
        color: [255, 255, 255, 255],
        mirror: false,
        grid: true,
        undo: [],
        redo: [],
        recent: []
    };
    const scale = Math.max(1, Math.floor(Math.min(360 / width, 360 / height)));

    container.innerHTML = `
        <div class="mcu-pe">
            <div class="mcu-pe-toolbar">
                ${[
                    ['pencil', 'bi-pencil', 'mcu_pe_pencil'],
                    ['eraser', 'bi-eraser', 'mcu_pe_eraser'],
                    ['fill', 'bi-paint-bucket', 'mcu_pe_fill'],
                    ['picker', 'bi-eyedropper', 'mcu_pe_picker']
                ].map(([id, icon, label]) => `<button type="button" class="mcu-pe-btn" data-tool="${id}" title="${escapeAttr(t(label))}"><i class="bi ${icon}"></i></button>`).join('')}
                <span class="mcu-toolbar-sep"></span>
                <button type="button" class="mcu-pe-btn" data-toggle="mirror" title="${escapeAttr(t('mcu_pe_mirror'))}"><i class="bi bi-symmetry-vertical"></i></button>
                <button type="button" class="mcu-pe-btn" data-toggle="grid" title="${escapeAttr(t('mcu_pe_grid'))}"><i class="bi bi-grid-3x3"></i></button>
                <span class="mcu-toolbar-sep"></span>
                <button type="button" class="mcu-pe-btn" data-action="undo" title="${escapeAttr(t('mcu_pe_undo'))}"><i class="bi bi-arrow-counterclockwise"></i></button>
                <button type="button" class="mcu-pe-btn" data-action="redo" title="${escapeAttr(t('mcu_pe_redo'))}"><i class="bi bi-arrow-clockwise"></i></button>
                ${original ? `<button type="button" class="mcu-pe-btn" data-action="reset" title="${escapeAttr(t('mcu_pe_reset'))}"><i class="bi bi-arrow-return-left"></i></button>` : ''}
            </div>
            <div class="mcu-pe-main">
                <div class="mcu-pe-stage"><canvas class="mcu-pe-view" width="${width * scale}" height="${height * scale}"></canvas></div>
                <div class="mcu-pe-side">
                    <div class="mcu-row">
                        <input type="color" class="mcu-pe-color" value="#ffffff">
                        <input type="text" class="mcu-input mcu-pe-hex" maxlength="9" spellcheck="false">
                    </div>
                    <label class="mcu-label">${escapeHtml(t('mcu_pe_opacity'))} <span class="mcu-pe-alpha-value"></span></label>
                    <input type="range" class="mcu-pe-alpha" min="0" max="255" step="1">
                    <div class="mcu-label">${escapeHtml(t('mcu_pe_recent'))}</div>
                    <div class="mcu-pe-swatches mcu-pe-recent"></div>
                    ${original ? `<div class="mcu-label">${escapeHtml(t('mcu_pe_palette'))}</div><div class="mcu-pe-swatches mcu-pe-palette"></div>` : ''}
                    <p class="mcu-muted mcu-pe-hint">${escapeHtml(t('mcu_pe_hint'))}</p>
                </div>
            </div>
            <div class="mcu-pe-status mcu-muted">${width} × ${height}</div>
        </div>`;

    const view = container.querySelector('.mcu-pe-view');
    const viewCtx = view.getContext('2d');
    const status = container.querySelector('.mcu-pe-status');
    const colorInput = container.querySelector('.mcu-pe-color');
    const hexInput = container.querySelector('.mcu-pe-hex');
    const alphaInput = container.querySelector('.mcu-pe-alpha');

    const toHex = ([r, g, b]) => '#' + [r, g, b].map(v => v.toString(16).padStart(2, '0')).join('');
    const colorKey = (c) => c.join(',');

    const render = () => {
        viewCtx.imageSmoothingEnabled = false;
        // Schachbrett für Transparenz
        for (let y = 0; y < height; y++) {
            for (let x = 0; x < width; x++) {
                viewCtx.fillStyle = (x + y) % 2 ? '#3a3a3a' : '#2c2c2c';
                viewCtx.fillRect(x * scale, y * scale, scale, scale);
            }
        }
        viewCtx.drawImage(canvas, 0, 0, width * scale, height * scale);
        if (state.grid && scale >= 6) {
            viewCtx.strokeStyle = 'rgba(255, 255, 255, 0.08)';
            viewCtx.lineWidth = 1;
            viewCtx.beginPath();
            for (let x = 1; x < width; x++) {
                viewCtx.moveTo(x * scale + 0.5, 0);
                viewCtx.lineTo(x * scale + 0.5, height * scale);
            }
            for (let y = 1; y < height; y++) {
                viewCtx.moveTo(0, y * scale + 0.5);
                viewCtx.lineTo(width * scale, y * scale + 0.5);
            }
            viewCtx.stroke();
            if (height > width && height % width === 0) {
                // Grenzen der Animationsbilder
                viewCtx.strokeStyle = 'rgba(255, 215, 0, 0.5)';
                viewCtx.beginPath();
                for (let y = width; y < height; y += width) {
                    viewCtx.moveTo(0, y * scale + 0.5);
                    viewCtx.lineTo(width * scale, y * scale + 0.5);
                }
                viewCtx.stroke();
            }
        }
    };

    const syncControls = () => {
        container.querySelectorAll('[data-tool]').forEach(b => b.classList.toggle('active', b.dataset.tool === state.tool));
        container.querySelector('[data-toggle="mirror"]').classList.toggle('active', state.mirror);
        container.querySelector('[data-toggle="grid"]').classList.toggle('active', state.grid);
        container.querySelector('[data-action="undo"]').disabled = !state.undo.length;
        container.querySelector('[data-action="redo"]').disabled = !state.redo.length;
        colorInput.value = toHex(state.color);
        hexInput.value = toHex(state.color) + (state.color[3] < 255 ? state.color[3].toString(16).padStart(2, '0') : '');
        alphaInput.value = state.color[3];
        container.querySelector('.mcu-pe-alpha-value').textContent = `${Math.round(state.color[3] / 2.55)} %`;
        const recent = container.querySelector('.mcu-pe-recent');
        recent.innerHTML = state.recent.map(c => `<button type="button" class="mcu-pe-swatch" data-color="${colorKey(c)}" style="--swatch: rgba(${c[0]}, ${c[1]}, ${c[2]}, ${c[3] / 255})"></button>`).join('')
            || `<span class="mcu-muted">–</span>`;
    };

    const setColor = (color) => {
        state.color = color.slice(0, 4);
        syncControls();
    };

    const rememberColor = () => {
        const key = colorKey(state.color);
        state.recent = [state.color.slice(), ...state.recent.filter(c => colorKey(c) !== key)].slice(0, 14);
    };

    if (original) {
        // Farben der Originaltextur als Palette
        const data = mcuImageData(original);
        const seen = new Map();
        for (let i = 0; i < data.data.length; i += 4) {
            if (data.data[i + 3] === 0) continue;
            const c = [data.data[i], data.data[i + 1], data.data[i + 2], data.data[i + 3]];
            seen.set(colorKey(c), c);
        }
        const palette = [...seen.values()]
            .sort((a, b) => (a[0] * 0.3 + a[1] * 0.59 + a[2] * 0.11) - (b[0] * 0.3 + b[1] * 0.59 + b[2] * 0.11))
            .slice(0, 48);
        container.querySelector('.mcu-pe-palette').innerHTML = palette.map(c => `<button type="button" class="mcu-pe-swatch" data-color="${colorKey(c)}" style="--swatch: rgba(${c[0]}, ${c[1]}, ${c[2]}, ${c[3] / 255})"></button>`).join('');
        if (palette.length) state.color = palette[Math.floor(palette.length / 2)].slice();
    }

    // ── Zeichnen ────────────────────────────────────────────────────────────
    const snapshot = () => ctx.getImageData(0, 0, width, height);
    const pushUndo = () => {
        state.undo.push(snapshot());
        if (state.undo.length > 60) state.undo.shift();
        state.redo = [];
    };
    const changed = () => {
        render();
        syncControls();
        onChange();
    };
    const pixel = (data, x, y) => {
        const i = (y * width + x) * 4;
        return [data.data[i], data.data[i + 1], data.data[i + 2], data.data[i + 3]];
    };
    const setPixel = (x, y, color) => {
        if (x < 0 || y < 0 || x >= width || y >= height) return;
        ctx.clearRect(x, y, 1, 1);
        if (color[3] > 0) {
            ctx.fillStyle = `rgba(${color[0]}, ${color[1]}, ${color[2]}, ${color[3] / 255})`;
            ctx.fillRect(x, y, 1, 1);
        }
    };
    const paint = (x, y) => {
        const color = state.tool === 'eraser' ? [0, 0, 0, 0] : state.color;
        setPixel(x, y, color);
        if (state.mirror) setPixel(width - 1 - x, y, color);
    };
    const line = (x0, y0, x1, y1) => {
        // Bresenham, damit schnelle Striche keine Lücken haben
        const dx = Math.abs(x1 - x0);
        const dy = -Math.abs(y1 - y0);
        const sx = x0 < x1 ? 1 : -1;
        const sy = y0 < y1 ? 1 : -1;
        let err = dx + dy;
        for (;;) {
            paint(x0, y0);
            if (x0 === x1 && y0 === y1) break;
            const e2 = 2 * err;
            if (e2 >= dy) { err += dy; x0 += sx; }
            if (e2 <= dx) { err += dx; y0 += sy; }
        }
    };
    const fill = (x, y) => {
        const data = snapshot();
        const target = pixel(data, x, y);
        const replacement = state.color;
        if (colorKey(target) === colorKey(replacement)) return;
        const stack = [[x, y]];
        const seen = new Uint8Array(width * height);
        while (stack.length) {
            const [cx, cy] = stack.pop();
            if (cx < 0 || cy < 0 || cx >= width || cy >= height || seen[cy * width + cx]) continue;
            seen[cy * width + cx] = 1;
            if (colorKey(pixel(data, cx, cy)) !== colorKey(target)) continue;
            const i = (cy * width + cx) * 4;
            data.data.set(replacement, i);
            stack.push([cx + 1, cy], [cx - 1, cy], [cx, cy + 1], [cx, cy - 1]);
        }
        ctx.putImageData(data, 0, 0);
    };

    const toPixel = (e) => {
        const rect = view.getBoundingClientRect();
        return [
            Math.floor(((e.clientX - rect.left) / rect.width) * width),
            Math.floor(((e.clientY - rect.top) / rect.height) * height)
        ];
    };
    let drawing = null;
    view.addEventListener('contextmenu', (e) => e.preventDefault());
    view.addEventListener('pointerdown', (e) => {
        const [x, y] = toPixel(e);
        if (x < 0 || y < 0 || x >= width || y >= height) return;
        if (e.button === 2 || state.tool === 'picker') {
            const c = pixel(snapshot(), x, y);
            if (c[3] > 0) setColor(c);
            if (state.tool === 'picker' && e.button !== 2) state.tool = 'pencil';
            syncControls();
            return;
        }
        pushUndo();
        if (state.tool === 'fill') {
            fill(x, y);
            rememberColor();
            changed();
            return;
        }
        drawing = [x, y];
        view.setPointerCapture(e.pointerId);
        paint(x, y);
        render();
    });
    view.addEventListener('pointermove', (e) => {
        const [x, y] = toPixel(e);
        const inside = x >= 0 && y >= 0 && x < width && y < height;
        status.textContent = inside ? `${x}, ${y} · ${width} × ${height}` : `${width} × ${height}`;
        if (!drawing || !inside) return;
        line(drawing[0], drawing[1], x, y);
        drawing = [x, y];
        render();
    });
    const endStroke = () => {
        if (!drawing) return;
        drawing = null;
        if (state.tool !== 'eraser') rememberColor();
        changed();
    };
    view.addEventListener('pointerup', endStroke);
    view.addEventListener('pointercancel', endStroke);

    const undo = () => {
        if (!state.undo.length) return;
        state.redo.push(snapshot());
        ctx.putImageData(state.undo.pop(), 0, 0);
        changed();
    };
    const redo = () => {
        if (!state.redo.length) return;
        state.undo.push(snapshot());
        ctx.putImageData(state.redo.pop(), 0, 0);
        changed();
    };

    container.querySelector('.mcu-pe-toolbar').addEventListener('click', (e) => {
        const btn = e.target.closest('button');
        if (!btn) return;
        if (btn.dataset.tool) state.tool = btn.dataset.tool;
        if (btn.dataset.toggle) {
            state[btn.dataset.toggle] = !state[btn.dataset.toggle];
            render();
        }
        if (btn.dataset.action === 'undo') undo();
        if (btn.dataset.action === 'redo') redo();
        if (btn.dataset.action === 'reset' && original) {
            pushUndo();
            ctx.clearRect(0, 0, width, height);
            ctx.drawImage(original, 0, 0);
            changed();
            return;
        }
        syncControls();
    });
    container.querySelector('.mcu-pe-side').addEventListener('click', (e) => {
        const swatch = e.target.closest('[data-color]');
        if (swatch) setColor(swatch.dataset.color.split(',').map(Number));
    });
    colorInput.addEventListener('input', () => {
        const [r, g, b] = mcuHexToRgb(colorInput.value);
        setColor([r, g, b, state.color[3] || 255]);
    });
    alphaInput.addEventListener('input', () => setColor([...state.color.slice(0, 3), Number(alphaInput.value)]));
    hexInput.addEventListener('change', () => {
        const match = /^#?([0-9a-f]{6})([0-9a-f]{2})?$/i.exec(hexInput.value.trim());
        if (!match) {
            syncControls();
            return;
        }
        const [r, g, b] = mcuHexToRgb(match[1]);
        setColor([r, g, b, match[2] ? parseInt(match[2], 16) : 255]);
    });

    const onKey = (e) => {
        if (!container.isConnected || e.target.closest?.('input, textarea, select')) return;
        const key = e.key.toLowerCase();
        if ((e.ctrlKey || e.metaKey) && key === 'z') {
            e.preventDefault();
            if (e.shiftKey) redo();
            else undo();
            return;
        }
        if ((e.ctrlKey || e.metaKey) && key === 'y') {
            e.preventDefault();
            redo();
            return;
        }
        if (e.ctrlKey || e.metaKey || e.altKey) return;
        const tools = { b: 'pencil', p: 'pencil', e: 'eraser', g: 'fill', f: 'fill', i: 'picker' };
        if (tools[key]) state.tool = tools[key];
        else if (key === 'm') state.mirror = !state.mirror;
        else return;
        syncControls();
    };
    document.addEventListener('keydown', onKey);

    render();
    syncControls();
    return {
        destroy() {
            document.removeEventListener('keydown', onKey);
        }
    };
}

/** Pixel-Daten eines Bildes oder Canvas. */
function mcuImageData(image) {
    const canvas = document.createElement('canvas');
    canvas.width = image.width;
    canvas.height = image.height;
    const ctx = canvas.getContext('2d', { willReadFrequently: true });
    ctx.drawImage(image, 0, 0);
    return ctx.getImageData(0, 0, image.width, image.height);
}

/** Kopie eines Bildes als bearbeitbares Canvas. */
function mcuCloneToCanvas(image) {
    const canvas = document.createElement('canvas');
    canvas.width = image.width;
    canvas.height = image.height;
    canvas.getContext('2d', { willReadFrequently: true }).drawImage(image, 0, 0);
    return canvas;
}
