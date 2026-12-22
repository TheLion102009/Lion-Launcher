/**
 * MC Utilities – Text & Farben: Farbtext-Editor (mit Code-Übersicht), Farbverläufe,
 * Schriften (Kapitälchen usw.) und Sonderzeichen.
 */

const MCU_TEXT_FORMATS = [
    { id: 'ampersand', label: '& Codes', convert: (segs) => mcuToLegacy(segs, '&', 'ampersand') },
    { id: 'section', label: '§ Codes', convert: (segs) => mcuToLegacy(segs, '§', 'bungee') },
    { id: 'motd', label: 'MOTD (server.properties)', convert: (segs) => 'motd=' + mcuToMotd(segs) },
    { id: 'tellraw', label: '/tellraw', convert: (segs) => `/tellraw @a ${mcuToJson(segs)}` },
    { id: 'json', label: 'JSON', convert: (segs) => mcuToJson(segs) },
    { id: 'minimessage', label: 'MiniMessage', convert: (segs) => mcuToMiniMessage(segs) }
];

function mcuRenderTextEditor(body, state) {
    state.text = state.text ?? '&6&lLion&e&lCraft &8» &7Survival & Minigames\n&aNew: &b&nEvents&r &a& more';
    state.format = state.format || 'ampersand';
    const formatButtons = [['l', 'B', 'mcu_fmt_bold'], ['o', 'I', 'mcu_fmt_italic'], ['n', 'U', 'mcu_fmt_underlined'], ['m', 'S', 'mcu_fmt_strikethrough'], ['k', '?!', 'mcu_fmt_obfuscated']];
    body.innerHTML = `
        <div class="mcu-card">
            <div class="mcu-color-toolbar">
                ${MCU_COLORS.map(c => `<button type="button" class="mcu-color-btn" style="background:${c.hex}" data-insert="&${c.code}" title="${escapeAttr(mcuColorLabel(c))} (&${c.code})"></button>`).join('')}
                <span class="mcu-toolbar-sep"></span>
                ${formatButtons.map(([code, label, key]) => `<button type="button" class="mcu-format-btn mcu-format-${code}" data-insert="&${code}" title="${escapeAttr(t(key))} (&${code})">${label}</button>`).join('')}
                <button type="button" class="mcu-format-btn" data-insert="&r" title="${escapeAttr(t('mcu_fmt_reset'))} (&r)"><i class="bi bi-eraser"></i></button>
                <input type="color" class="mcu-color-input" id="mcu-ct-hex" value="#ff8800" title="${escapeAttr(t('mcu_text_custom_color'))}">
            </div>
            <textarea id="mcu-ct-input" class="mcu-input mcu-textarea" rows="3" spellcheck="false"></textarea>
            <div class="mcu-mc-preview mcu-mc-text" id="mcu-ct-preview"></div>
        </div>
        <div class="mcu-card">
            <div class="mcu-tabs" id="mcu-ct-tabs">${MCU_TEXT_FORMATS.map(f => `<button type="button" data-format="${f.id}">${escapeHtml(f.label)}</button>`).join('')}</div>
            ${mcuOutput('mcu-ct-output', t('mcu_output'))}
            <p class="mcu-muted" id="mcu-ct-length"></p>
        </div>
        <details class="mcu-card mcu-details">
            <summary>${escapeHtml(t('mcu_text_reference'))}</summary>
            <p class="mcu-muted">${escapeHtml(t('mcu_text_reference_hint'))}</p>
            <div class="mcu-code-grid">
                ${MCU_COLORS.map(c => `
                    <button type="button" class="mcu-code-tile" data-copy-text="&${c.code}" title="§${c.code} · ${c.id} · ${c.hex}">
                        <span class="mcu-swatch" style="background:${c.hex}"></span>
                        <code>&amp;${c.code}</code><span>${escapeHtml(mcuColorLabel(c))}</span>
                    </button>`).join('')}
                ${formatButtons.map(([code, , key]) => `
                    <button type="button" class="mcu-code-tile" data-copy-text="&${code}">
                        <code>&amp;${code}</code><span>${escapeHtml(t(key))}</span>
                    </button>`).join('')}
            </div>
            <p class="mcu-muted">${escapeHtml(t('mcu_text_hex_hint'))}</p>
        </details>`;
    const input = body.querySelector('#mcu-ct-input');
    const preview = body.querySelector('#mcu-ct-preview');
    const output = body.querySelector('#mcu-ct-output');
    input.value = state.text;
    const update = () => {
        state.text = input.value;
        const segments = mcuParseLegacy(state.text);
        preview.innerHTML = mcuSegmentsHtml(segments.length ? segments : [{ ...mcuEmptyStyle(), text: ' ' }]);
        const converted = MCU_TEXT_FORMATS.find(f => f.id === state.format).convert(segments);
        output.textContent = converted;
        body.querySelector('#mcu-ct-length').textContent = mt('mcu_chars', { count: converted.length });
        body.querySelectorAll('#mcu-ct-tabs button').forEach(b => b.classList.toggle('active', b.dataset.format === state.format));
    };
    const insert = (code) => {
        input.setRangeText(code, input.selectionStart, input.selectionEnd, 'end');
        input.focus();
        update();
    };
    body.querySelectorAll('[data-insert]').forEach(btn => btn.addEventListener('click', () => insert(btn.dataset.insert)));
    body.querySelector('#mcu-ct-hex').addEventListener('change', (e) => insert('&' + e.target.value.toUpperCase()));
    body.querySelector('#mcu-ct-tabs').addEventListener('click', (e) => {
        const btn = e.target.closest('button');
        if (btn) { state.format = btn.dataset.format; update(); }
    });
    input.addEventListener('input', update);
    update();
    return mcuAnimateObfuscated(preview);
}

const MCU_GRADIENT_PRESETS = [
    ['#FFD700', '#FF8C00'], ['#FF512F', '#F09819', '#FFD200'], ['#00C6FF', '#0072FF'], ['#DA22FF', '#9733EE'],
    ['#11998E', '#38EF7D'], ['#F00000', '#FF8000', '#FFF000'], ['#FF0000', '#FF8000', '#FFFF00', '#00FF00', '#00FFFF', '#0000FF', '#8000FF']
];

const MCU_GRADIENT_FORMATS = [
    { id: 'ampersand', label: '&#RRGGBB (Essentials)' },
    { id: 'bungee', label: '&x&R&R&G&G&B&B (Spigot)' },
    { id: 'section', label: '§x§R§R… (Vanilla)' },
    { id: 'motd', label: 'MOTD (server.properties)' },
    { id: 'minimessage', label: 'MiniMessage <gradient>' },
    { id: 'minimessage-chars', label: 'MiniMessage', key: 'mcu_gr_per_char' },
    { id: 'tellraw', label: '/tellraw (JSON)' }
];

function mcuGradientColor(stops, t) {
    if (stops.length === 1) return stops[0];
    const scaled = t * (stops.length - 1);
    const index = Math.min(stops.length - 2, Math.floor(scaled));
    const local = scaled - index;
    const a = mcuHexToRgb(stops[index]);
    const b = mcuHexToRgb(stops[index + 1]);
    return mcuRgbToHex(a.map((v, i) => v + (b[i] - v) * local));
}

/** Text → Abschnitte mit einer Farbe pro Zeichen (Leerzeichen bekommen keinen eigenen Code). */
function mcuGradientSegments(text, stops, formats) {
    const chars = [...text];
    const visible = chars.filter(c => c.trim()).length;
    const segments = [];
    let index = 0;
    for (const ch of chars) {
        if (!ch.trim() && segments.length) {
            segments[segments.length - 1].text += ch;
            continue;
        }
        segments.push({ ...mcuEmptyStyle(), ...formats, color: mcuGradientColor(stops, visible > 1 ? index / (visible - 1) : 0), text: ch });
        if (ch.trim()) index++;
    }
    return segments;
}

function mcuRenderGradient(body, state) {
    state.text = state.text ?? 'LionCraft Network';
    state.stops = state.stops || ['#FFD700', '#FF8C00'];
    state.format = state.format || 'ampersand';
    state.formats = state.formats || { bold: true, italic: false, underlined: false, strikethrough: false };
    body.innerHTML = `
        <div class="mcu-card">
            <input type="text" id="mcu-gr-text" class="mcu-input" spellcheck="false">
            <div class="mcu-row mcu-wrap">
                <div class="mcu-gradient-stops" id="mcu-gr-stops"></div>
                <button type="button" class="mcu-btn mcu-btn-small" id="mcu-gr-add"><i class="bi bi-plus"></i> ${escapeHtml(t('mcu_gr_add_color'))}</button>
                <button type="button" class="mcu-btn mcu-btn-small" id="mcu-gr-reverse" title="${escapeAttr(t('mcu_gr_reverse'))}"><i class="bi bi-arrow-left-right"></i></button>
                <span class="mcu-grow"></span>
                ${MCU_GRADIENT_PRESETS.map((colors, i) => `<button type="button" class="mcu-gradient-chip" data-preset="${i}" style="background:linear-gradient(90deg, ${colors.join(', ')})"></button>`).join('')}
            </div>
            <div class="mcu-checks mcu-checks-inline">
                ${['bold', 'italic', 'underlined', 'strikethrough'].map(id => `<label><input type="checkbox" data-format-toggle="${id}"> ${escapeHtml(t(`mcu_fmt_${id}`))}</label>`).join('')}
            </div>
            <div class="mcu-mc-preview mcu-mc-text mcu-mc-preview-big" id="mcu-gr-preview"></div>
        </div>
        <div class="mcu-card">
            <select id="mcu-gr-format" class="mcu-input">${MCU_GRADIENT_FORMATS.map(f => `<option value="${f.id}">${escapeHtml(f.key ? `${f.label} (${t(f.key)})` : f.label)}</option>`).join('')}</select>
            ${mcuOutput('mcu-gr-output', t('mcu_output'))}
            <p class="mcu-muted" id="mcu-gr-length"></p>
        </div>`;
    const textInput = body.querySelector('#mcu-gr-text');
    const stopsBox = body.querySelector('#mcu-gr-stops');
    const formatSelect = body.querySelector('#mcu-gr-format');
    textInput.value = state.text;
    formatSelect.value = state.format;

    const renderStops = () => {
        stopsBox.innerHTML = state.stops.map((c, i) => `
            <div class="mcu-stop">
                <input type="color" value="${c.toLowerCase()}" data-stop="${i}">
                ${state.stops.length > 2 ? `<button type="button" data-remove="${i}" title="${escapeAttr(t('mcu_remove'))}"><i class="bi bi-x"></i></button>` : ''}
            </div>`).join('');
        stopsBox.querySelectorAll('[data-stop]').forEach(input => input.addEventListener('input', () => {
            state.stops[Number(input.dataset.stop)] = input.value.toUpperCase();
            update();
        }));
        stopsBox.querySelectorAll('[data-remove]').forEach(btn => btn.addEventListener('click', () => {
            state.stops.splice(Number(btn.dataset.remove), 1);
            renderStops();
            update();
        }));
    };
    const update = () => {
        const segments = mcuGradientSegments(state.text, state.stops, state.formats);
        body.querySelector('#mcu-gr-preview').innerHTML = mcuSegmentsHtml(segments.length ? segments : [{ ...mcuEmptyStyle(), text: ' ' }]);
        let output;
        const formatTags = MCU_FORMATS.filter(f => state.formats[f.id]);
        switch (state.format) {
            case 'ampersand': output = mcuToLegacy(segments, '&', 'ampersand'); break;
            case 'bungee': output = mcuToLegacy(segments, '&', 'bungee'); break;
            case 'section': output = mcuToLegacy(segments, '§', 'bungee'); break;
            case 'motd': output = 'motd=' + mcuToMotd(segments); break;
            case 'minimessage': {
                const open = formatTags.map(f => `<${f.mini}>`).join('');
                const close = [...formatTags].reverse().map(f => `</${f.mini}>`).join('');
                const text = state.text.replace(/\\/g, '\\\\').replace(/</g, '\\<');
                output = `${open}<gradient:${state.stops.map(c => c.toLowerCase()).join(':')}>${text}</gradient>${close}`;
                break;
            }
            case 'minimessage-chars': output = mcuToMiniMessage(segments); break;
            default: output = `/tellraw @a ${mcuToJson(segments)}`;
        }
        body.querySelector('#mcu-gr-output').textContent = output;
        body.querySelector('#mcu-gr-length').textContent = mt(output.length > 256 ? 'mcu_chars_too_long' : 'mcu_chars', { count: output.length });
    };
    textInput.addEventListener('input', () => { state.text = textInput.value; update(); });
    formatSelect.addEventListener('change', () => { state.format = formatSelect.value; update(); });
    body.querySelector('#mcu-gr-add').addEventListener('click', () => {
        if (state.stops.length >= 8) return;
        state.stops.push(state.stops[state.stops.length - 1]);
        renderStops();
        update();
    });
    body.querySelector('#mcu-gr-reverse').addEventListener('click', () => {
        state.stops.reverse();
        renderStops();
        update();
    });
    body.querySelectorAll('[data-preset]').forEach(btn => btn.addEventListener('click', () => {
        state.stops = [...MCU_GRADIENT_PRESETS[Number(btn.dataset.preset)]];
        renderStops();
        update();
    }));
    body.querySelectorAll('[data-format-toggle]').forEach(input => {
        input.checked = !!state.formats[input.dataset.formatToggle];
        input.addEventListener('change', () => { state.formats[input.dataset.formatToggle] = input.checked; update(); });
    });
    renderStops();
    update();
}

const MCU_SMALL_CAPS = { a: 'ᴀ', b: 'ʙ', c: 'ᴄ', d: 'ᴅ', e: 'ᴇ', f: 'ꜰ', g: 'ɢ', h: 'ʜ', i: 'ɪ', j: 'ᴊ', k: 'ᴋ', l: 'ʟ', m: 'ᴍ', n: 'ɴ', o: 'ᴏ', p: 'ᴘ', q: 'ǫ', r: 'ʀ', s: 'ꜱ', t: 'ᴛ', u: 'ᴜ', v: 'ᴠ', w: 'ᴡ', x: 'x', y: 'ʏ', z: 'ᴢ', ä: 'ᴀ̈', ö: 'ᴏ̈', ü: 'ᴜ̈' };
const MCU_SUPERSCRIPT = { a: 'ᵃ', b: 'ᵇ', c: 'ᶜ', d: 'ᵈ', e: 'ᵉ', f: 'ᶠ', g: 'ᵍ', h: 'ʰ', i: 'ⁱ', j: 'ʲ', k: 'ᵏ', l: 'ˡ', m: 'ᵐ', n: 'ⁿ', o: 'ᵒ', p: 'ᵖ', q: 'ᑫ', r: 'ʳ', s: 'ˢ', t: 'ᵗ', u: 'ᵘ', v: 'ᵛ', w: 'ʷ', x: 'ˣ', y: 'ʸ', z: 'ᶻ', 0: '⁰', 1: '¹', 2: '²', 3: '³', 4: '⁴', 5: '⁵', 6: '⁶', 7: '⁷', 8: '⁸', 9: '⁹', '+': '⁺', '-': '⁻', '=': '⁼', '(': '⁽', ')': '⁾' };
const MCU_UPSIDE_DOWN = { a: 'ɐ', b: 'q', c: 'ɔ', d: 'p', e: 'ǝ', f: 'ɟ', g: 'ƃ', h: 'ɥ', i: 'ᴉ', j: 'ɾ', k: 'ʞ', l: 'l', m: 'ɯ', n: 'u', o: 'o', p: 'd', q: 'b', r: 'ɹ', s: 's', t: 'ʇ', u: 'n', v: 'ʌ', w: 'ʍ', x: 'x', y: 'ʎ', z: 'z', '.': '˙', ',': "'", '?': '¿', '!': '¡', "'": ',', '(': ')', ')': '(', '[': ']', ']': '[', '<': '>', '>': '<', '_': '‾', 1: 'Ɩ', 2: 'ᄅ', 3: 'Ɛ', 4: 'ㄣ', 5: 'ϛ', 6: '9', 7: 'ㄥ', 8: '8', 9: '6', 0: '0' };

function mcuMapChars(text, map, { keepUpper = false } = {}) {
    return [...text].map(ch => {
        if (keepUpper && ch !== ch.toLowerCase()) return ch;
        return map[ch.toLowerCase()] ?? ch;
    }).join('');
}

function mcuFullWidth(text) {
    return [...text].map(ch => {
        const code = ch.codePointAt(0);
        if (code === 32) return '　';
        if (code > 32 && code < 127) return String.fromCodePoint(code + 0xFEE0);
        return ch;
    }).join('');
}

function mcuRenderFonts(body, state) {
    state.text = state.text ?? 'Welcome to LionCraft';
    state.keepUpper = state.keepUpper ?? false;
    const styles = [
        { id: 'smallcaps', label: 'mcu_font_smallcaps', convert: (text) => mcuMapChars(text, MCU_SMALL_CAPS, { keepUpper: state.keepUpper }) },
        { id: 'superscript', label: 'mcu_font_superscript', convert: (text) => mcuMapChars(text, MCU_SUPERSCRIPT, { keepUpper: state.keepUpper }) },
        { id: 'fullwidth', label: 'mcu_font_fullwidth', convert: mcuFullWidth },
        { id: 'upsidedown', label: 'mcu_font_upsidedown', convert: (text) => [...mcuMapChars(text, MCU_UPSIDE_DOWN)].reverse().join('') }
    ];
    body.innerHTML = `
        <div class="mcu-card">
            <textarea id="mcu-st-input" class="mcu-input mcu-textarea" rows="2" spellcheck="false"></textarea>
            <label class="mcu-check"><input type="checkbox" id="mcu-st-upper"> ${escapeHtml(t('mcu_font_keep_upper'))}</label>
        </div>
        <div class="mcu-card">${styles.map(s => mcuOutput(`mcu-st-${s.id}`, t(s.label))).join('')}</div>
        <p class="mcu-muted">${escapeHtml(t('mcu_font_hint'))}</p>`;
    const input = body.querySelector('#mcu-st-input');
    const upper = body.querySelector('#mcu-st-upper');
    input.value = state.text;
    upper.checked = state.keepUpper;
    const update = () => {
        for (const style of styles) body.querySelector(`#mcu-st-${style.id}`).textContent = style.convert(state.text);
    };
    input.addEventListener('input', () => { state.text = input.value; update(); });
    upper.addEventListener('change', () => { state.keepUpper = upper.checked; update(); });
    update();
}

const MCU_SYMBOLS = [
    { label: 'mcu_sym_arrows', chars: '← ↑ → ↓ ↔ ↕ ↖ ↗ ↘ ↙ ⇐ ⇑ ⇒ ⇓ ⇔ ➜ ➔ ➤ ➥ ➦ ➨ ➩ ➪ ➭ ➯ ➱ ➲ ⟵ ⟶ ⟷ ↩ ↪ ↺ ↻ ⤴ ⤵ ▲ ▼ ◀ ▶ ▸ ◂ ▴ ▾ » « › ‹' },
    { label: 'mcu_sym_stars', chars: '★ ☆ ✦ ✧ ✩ ✪ ✫ ✬ ✭ ✮ ✯ ✰ ✱ ✲ ✳ ✴ ✵ ✶ ✷ ✸ ✹ ✺ ✻ ✼ ✽ ✾ ✿ ❀ ❁ ❂ ❃ ❄ ❅ ❆ ❇ ❈ ❉ ❊ ❋ ⁂ ※ ⚝' },
    { label: 'mcu_sym_hearts', chars: '❤ ♥ ♡ ❥ ❣ ❦ ❧ ♠ ♤ ♣ ♧ ♦ ♢ ☙' },
    { label: 'mcu_sym_combat', chars: '⚔ 🗡 🏹 🛡 ⛏ 🪓 🔱 ⚒ ⚓ ⚖ ⚗ ⚙ ⛓ ☠ ☢ ☣ ⚠ ⚡ 🔥 💣' },
    { label: 'mcu_sym_checks', chars: '✔ ✓ ✗ ✘ ✕ ✖ ☐ ☑ ☒ ✚ ✛ ✜ ✝ ✞ ✟ ✠ ☩ ☨ ⊕ ⊗ ⊘ ⊙ ⊚ ⊛ ● ○ ◉ ◎ ◌ ◍ ◆ ◇ ◈ ■ □ ▪ ▫ ▬ ▭' },
    { label: 'mcu_sym_blocks', chars: '█ ▓ ▒ ░ ▀ ▄ ▌ ▐ ▖ ▗ ▘ ▙ ▚ ▛ ▜ ▝ ▞ ▟ ▁ ▂ ▃ ▅ ▆ ▇ ▉ ▊ ▋ ▍ ▎ ▏ ━ ┃ ┏ ┓ ┗ ┛ ┣ ┫ ┳ ┻ ╋ ═ ║ ╔ ╗ ╚ ╝ ╠ ╣ ╦ ╩ ╬' },
    { label: 'mcu_sym_weather', chars: '☀ ☁ ☂ ☃ ☄ ☾ ☽ ❄ ☔ ⛅ ⛈ ☘ ⚘ ♨ ⛰ 🌊 🌙' },
    { label: 'mcu_sym_music', chars: '♩ ♪ ♫ ♬ ♭ ♮ ♯ 🎵 🎶' },
    { label: 'mcu_sym_games', chars: '♔ ♕ ♖ ♗ ♘ ♙ ♚ ♛ ♜ ♝ ♞ ♟ ⚀ ⚁ ⚂ ⚃ ⚄ ⚅ 🎲' },
    { label: 'mcu_sym_numbers', chars: '① ② ③ ④ ⑤ ⑥ ⑦ ⑧ ⑨ ⑩ ⑪ ⑫ ⑬ ⑭ ⑮ ⑯ ⑰ ⑱ ⑲ ⑳ ❶ ❷ ❸ ❹ ❺ ❻ ❼ ❽ ❾ ❿ Ⅰ Ⅱ Ⅲ Ⅳ Ⅴ Ⅵ Ⅶ Ⅷ Ⅸ Ⅹ' },
    { label: 'mcu_sym_math', chars: '€ $ £ ¥ ¢ ₿ ₽ ₹ ¤ ± × ÷ ≈ ≠ ≤ ≥ ∞ √ ∑ ∏ π µ ° ‰ ½ ⅓ ¼ ¾ ² ³' },
    { label: 'mcu_sym_misc', chars: '☺ ☻ ☹ ♀ ♂ ⚥ ☮ ☯ ☪ ☸ ✌ ☝ ✍ ✉ ✎ ✏ ✐ ⌚ ⌛ ⏳ ☎ ☏ ⌂ ⚑ ⚐ ♻ © ® ™ § ¶ † ‡ • ¦ ¨ ‼ ⁉' }
];

function mcuRenderSymbols(body) {
    body.innerHTML = `
        <p class="mcu-muted">${escapeHtml(t('mcu_sym_hint'))}</p>
        <div class="mcu-card">
            ${MCU_SYMBOLS.map(group => `
                <h4>${escapeHtml(t(group.label))}</h4>
                <div class="mcu-symbol-grid">
                    ${group.chars.split(/\s+/).filter(Boolean).map(ch => {
                        const code = 'U+' + ch.codePointAt(0).toString(16).toUpperCase().padStart(4, '0');
                        return `<button type="button" class="mcu-symbol" data-copy-text="${escapeAttr(ch)}" title="${code}">${escapeHtml(ch)}</button>`;
                    }).join('')}
                </div>`).join('')}
        </div>`;
}

mcuRegister({
    id: 'text',
    icon: 'bi-fonts',
    name: 'mcu_text_name',
    desc: 'mcu_text_desc',
    render(body, state) {
        return mcuTabs(body, state, [
            { id: 'editor', label: 'mcu_tab_editor', icon: 'bi-palette2', render: mcuRenderTextEditor },
            { id: 'gradient', label: 'mcu_tab_gradient', icon: 'bi-rainbow', render: mcuRenderGradient },
            { id: 'fonts', label: 'mcu_tab_fonts', icon: 'bi-type', render: mcuRenderFonts },
            { id: 'symbols', label: 'mcu_tab_symbols', icon: 'bi-emoji-smile', render: mcuRenderSymbols }
        ]);
    }
});
