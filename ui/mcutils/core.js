/**
 * Lion Launcher – MC Utilities: Grundgerüst
 *
 * Wenige, kompakte Werkzeuge (teils mit Unter-Tabs). Texte kommen über t() aus
 * mcutils/i18n.js (Englisch + Deutsch, andere Sprachen fallen auf Englisch zurück).
 *
 * Nutzt globale Helfer aus app.js: invoke, showToast, escapeHtml, escapeAttr,
 * getUiPref/setUiPref, navigateToPage/switchPage.
 */

/** Alle Werkzeuge: { id, icon, name, desc, render(body, state) → Aufräumfunktion? } */
const MCU_TOOLS = [];
/** Zustand je Werkzeug – bleibt beim Wechseln erhalten. */
const mcuState = {};
let mcuInitialized = false;
let mcuActiveTool = null;
let mcuCleanup = null;
let mcuSuspended = false;

function mcuRegister(tool) {
    MCU_TOOLS.push(tool);
}

/** Übersetzung mit Platzhaltern: mt('mcu_x', { count: 3 }) ersetzt {count}. */
function mt(key, vars = null) {
    let text = t(key);
    if (vars) {
        for (const [name, value] of Object.entries(vars)) text = text.split(`{${name}}`).join(String(value));
    }
    return text;
}

// ── Seite ───────────────────────────────────────────────────────────────────

/** Wird beim Öffnen der Seite aufgerufen (switchPage). */
function initMcUtils() {
    if (!mcuInitialized) {
        mcuInitialized = true;
        const panel = document.getElementById('mcu-panel');
        panel?.addEventListener('click', (e) => {
            const copyBtn = e.target.closest('[data-copy]');
            if (copyBtn) {
                mcuCopy(document.getElementById(copyBtn.dataset.copy)?.textContent || '');
                return;
            }
            const copyText = e.target.closest('[data-copy-text]');
            if (copyText) mcuCopy(copyText.dataset.copyText);
        });
        mcuRenderToolList();
        const saved = getUiPref('mcuTool');
        mcuOpenTool(MCU_TOOLS.some(tool => tool.id === saved) ? saved : MCU_TOOLS[0]?.id);
        return;
    }
    if (mcuSuspended) {
        mcuSuspended = false;
        mcuRenderToolList();
        mcuOpenTool(mcuActiveTool);
    }
}

/** Beim Verlassen der Seite: Animationen, Sounds und 3D-Ansichten stoppen. */
function suspendMcUtils() {
    if (!mcuInitialized || mcuSuspended) return;
    mcuSuspended = true;
    mcuRunCleanup();
    mcuStopSounds();
}

function mcuRunCleanup() {
    if (typeof mcuCleanup === 'function') {
        try { mcuCleanup(); } catch (_e) { /* egal */ }
    }
    mcuCleanup = null;
}

function mcuRenderToolList() {
    const list = document.getElementById('mcu-tool-list');
    if (!list) return;
    list.innerHTML = MCU_TOOLS.map(tool => `
        <button type="button" class="mcu-tool-btn ${tool.id === mcuActiveTool ? 'active' : ''}" data-tool="${tool.id}" title="${escapeAttr(t(tool.desc))}">
            <i class="bi ${tool.icon}"></i><span>${escapeHtml(t(tool.name))}</span>
        </button>`).join('');
    list.querySelectorAll('.mcu-tool-btn').forEach(btn => {
        btn.addEventListener('click', () => mcuOpenTool(btn.dataset.tool));
    });
}

function mcuOpenTool(id) {
    mcuRunCleanup();
    const tool = MCU_TOOLS.find(t => t.id === id) || MCU_TOOLS[0];
    if (!tool) return;
    mcuActiveTool = tool.id;
    setUiPref('mcuTool', tool.id);
    document.querySelectorAll('#mcu-tool-list .mcu-tool-btn').forEach(btn => {
        btn.classList.toggle('active', btn.dataset.tool === tool.id);
    });

    const panel = document.getElementById('mcu-panel');
    if (!panel) return;
    panel.scrollTop = 0;
    panel.innerHTML = `
        <header class="mcu-panel-head">
            <div class="mcu-panel-icon"><i class="bi ${tool.icon}"></i></div>
            <div>
                <h2>${escapeHtml(t(tool.name))}</h2>
                <p>${escapeHtml(t(tool.desc))}</p>
            </div>
        </header>
        <div class="mcu-body"></div>`;
    const body = panel.querySelector('.mcu-body');
    mcuState[tool.id] = mcuState[tool.id] || {};
    try {
        mcuCleanup = tool.render(body, mcuState[tool.id]) || null;
    } catch (error) {
        console.error(error);
        body.innerHTML = `<div class="mcu-error">${escapeHtml(mt('mcu_tool_failed', { error: String(error) }))}</div>`;
    }
}

/**
 * Unter-Tabs innerhalb eines Werkzeugs. tabs: [{ id, label, icon, render(container, state) }].
 * Gibt eine Aufräumfunktion zurück.
 */
function mcuTabs(body, state, tabs) {
    state.tab = tabs.some(tab => tab.id === state.tab) ? state.tab : tabs[0].id;
    body.innerHTML = `
        <div class="mcu-subtabs" role="tablist">
            ${tabs.map(tab => `<button type="button" role="tab" data-subtab="${tab.id}"><i class="bi ${tab.icon}"></i>${escapeHtml(t(tab.label))}</button>`).join('')}
        </div>
        <div class="mcu-subtab-body"></div>`;
    const container = body.querySelector('.mcu-subtab-body');
    let cleanup = null;
    const open = (id) => {
        if (typeof cleanup === 'function') {
            try { cleanup(); } catch (_e) { /* egal */ }
        }
        cleanup = null;
        state.tab = id;
        body.querySelectorAll('[data-subtab]').forEach(btn => btn.classList.toggle('active', btn.dataset.subtab === id));
        const tab = tabs.find(tab => tab.id === id);
        state[id] = state[id] || {};
        container.innerHTML = '';
        cleanup = tab.render(container, state[id]) || null;
    };
    body.querySelector('.mcu-subtabs').addEventListener('click', (e) => {
        const btn = e.target.closest('[data-subtab]');
        if (btn && btn.dataset.subtab !== state.tab) open(btn.dataset.subtab);
    });
    open(state.tab);
    return () => {
        if (typeof cleanup === 'function') cleanup();
    };
}

// ── Allgemeine Helfer ───────────────────────────────────────────────────────

async function mcuCopy(text) {
    if (!text) return;
    try {
        await navigator.clipboard.writeText(text);
    } catch (_e) {
        const area = document.createElement('textarea');
        area.value = text;
        area.style.position = 'fixed';
        area.style.opacity = '0';
        document.body.appendChild(area);
        area.select();
        document.execCommand('copy');
        area.remove();
    }
    showToast(t('mcu_copied'), 'success', 1600);
}

/** Speichern-Dialog: entweder Data-URL/Base64 (`dataUrl`) oder Text. */
async function mcuSave(fileName, { dataUrl = null, text = null } = {}) {
    try {
        const path = await invoke('mcutils_save_file', { fileName, dataBase64: dataUrl, text });
        if (path) showToast(mt('mcu_saved_to', { path }), 'success', 3500);
        return path;
    } catch (error) {
        showToast(mt('mcu_save_failed', { error }), 'error', 4500);
        return null;
    }
}

/** Ausgabe-Block mit Kopieren-Knopf; Inhalt später per textContent setzen. */
function mcuOutput(id, label, { save = false } = {}) {
    return `
        <div class="mcu-output">
            <div class="mcu-output-head">
                <span>${escapeHtml(label)}</span>
                <div class="mcu-output-actions">
                    ${save ? `<button type="button" class="mcu-icon-btn" data-save="${id}" title="${escapeAttr(t('mcu_save_file'))}"><i class="bi bi-download"></i></button>` : ''}
                    <button type="button" class="mcu-icon-btn" data-copy="${id}" title="${escapeAttr(t('mcu_copy'))}"><i class="bi bi-clipboard"></i></button>
                </div>
            </div>
            <pre id="${id}" class="mcu-code"></pre>
        </div>`;
}

function mcuClamp(value, min, max) {
    return Math.min(max, Math.max(min, value));
}

function mcuSpinner(text = null) {
    return `<div class="mcu-loading"><div class="spinner"></div><span>${escapeHtml(text || t('mcu_loading'))}</span></div>`;
}

function mcuLoadImage(src) {
    return new Promise((resolve, reject) => {
        const img = new Image();
        img.onload = () => resolve(img);
        img.onerror = () => reject(new Error('image'));
        img.src = src;
    });
}

function mcuReadFile(file) {
    return new Promise((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(reader.result);
        reader.onerror = () => reject(reader.error);
        reader.readAsDataURL(file);
    });
}

/** Sprache des Launchers → Minecraft-Sprachcode (für Item-Namen und Untertitel). */
function mcuGameLanguage() {
    const map = { de: 'de_de', en: 'en_us', zh: 'zh_cn', ja: 'ja_jp', ru: 'ru_ru', fr: 'fr_fr', es: 'es_es', pt: 'pt_br', ko: 'ko_kr', pl: 'pl_pl' };
    return map[typeof currentLanguage === 'string' ? currentLanguage : 'en'] || 'en_us';
}

/** Zahlen im Format der Launcher-Sprache. */
function mcuNumber(value, digits = 0) {
    const locale = typeof currentLanguage === 'string' ? currentLanguage : 'en';
    return Number(value).toLocaleString(locale, { maximumFractionDigits: digits });
}

function mcuGoToPage(page) {
    if (typeof navigateToPage === 'function') navigateToPage(page);
    else switchPage(page);
}

/** Java-Profile (Horizon hat keine Java-Resource-Packs). */
async function mcuJavaProfiles() {
    try {
        const list = await invoke('get_profiles');
        return (list?.profiles || []).filter(p => p?.loader?.loader !== 'horizon');
    } catch (_e) {
        return [];
    }
}

/** <option>-Liste für eine Profil-Auswahl. */
function mcuProfileOptions(profiles, selectedId) {
    return profiles.map(p => `<option value="${escapeAttr(p.id)}" ${p.id === selectedId ? 'selected' : ''}>${escapeHtml(p.name)} · ${escapeHtml(p.minecraft_version)}</option>`).join('');
}

// ── Sounds (nativ über das Backend, nicht über Web Audio) ───────────────────

/** sounds: [{ name, volume, pitch, at_ms }] */
async function mcuPlaySounds(sounds, { replace = false } = {}) {
    try {
        await invoke('mcutils_play_sounds', { sounds, replace });
        return true;
    } catch (error) {
        showToast(mt('mcu_sound_failed', { error }), 'error', 4500);
        return false;
    }
}

function mcuStopSounds() {
    invoke('mcutils_stop_sounds').catch(() => {});
}

// ── Minecraft-Farben und Formatierung ───────────────────────────────────────

const MCU_COLORS = [
    { code: '0', id: 'black', hex: '#000000' },
    { code: '1', id: 'dark_blue', hex: '#0000AA' },
    { code: '2', id: 'dark_green', hex: '#00AA00' },
    { code: '3', id: 'dark_aqua', hex: '#00AAAA' },
    { code: '4', id: 'dark_red', hex: '#AA0000' },
    { code: '5', id: 'dark_purple', hex: '#AA00AA' },
    { code: '6', id: 'gold', hex: '#FFAA00' },
    { code: '7', id: 'gray', hex: '#AAAAAA' },
    { code: '8', id: 'dark_gray', hex: '#555555' },
    { code: '9', id: 'blue', hex: '#5555FF' },
    { code: 'a', id: 'green', hex: '#55FF55' },
    { code: 'b', id: 'aqua', hex: '#55FFFF' },
    { code: 'c', id: 'red', hex: '#FF5555' },
    { code: 'd', id: 'light_purple', hex: '#FF55FF' },
    { code: 'e', id: 'yellow', hex: '#FFFF55' },
    { code: 'f', id: 'white', hex: '#FFFFFF' }
];

const MCU_FORMATS = [
    { code: 'k', id: 'obfuscated', mini: 'obf' },
    { code: 'l', id: 'bold', mini: 'b' },
    { code: 'm', id: 'strikethrough', mini: 'st' },
    { code: 'n', id: 'underlined', mini: 'u' },
    { code: 'o', id: 'italic', mini: 'i' }
];

const MCU_FORMAT_IDS = MCU_FORMATS.map(f => f.id);

function mcuColorLabel(color) {
    return t(`mcu_color_${color.id}`);
}

/** Schatten wie im Spiel: Textfarbe auf ein Viertel abgedunkelt. */
function mcuShadowColor(hex) {
    const value = parseInt(hex.slice(1), 16);
    return `rgb(${((value >> 16) & 255) >> 2}, ${((value >> 8) & 255) >> 2}, ${(value & 255) >> 2})`;
}

function mcuEmptyStyle() {
    return { color: null, colorId: null, obfuscated: false, bold: false, strikethrough: false, underlined: false, italic: false };
}

/**
 * Zerlegt Text mit Farbcodes (&/§, &#RRGGBB, &x&R&R&G&G&B&B) in Abschnitte mit Stil.
 * Wie im Spiel setzt eine Farbe die Formatierung zurück.
 */
function mcuParseLegacy(text, prefixes = '&§') {
    const segments = [];
    let style = mcuEmptyStyle();
    let buffer = '';
    const flush = () => {
        if (buffer) segments.push({ ...style, text: buffer });
        buffer = '';
    };
    const isHex = (s) => /^[0-9a-fA-F]+$/.test(s);
    for (let i = 0; i < text.length; i++) {
        const ch = text[i];
        if (!prefixes.includes(ch) || i + 1 >= text.length) {
            buffer += ch;
            continue;
        }
        const next = text[i + 1].toLowerCase();
        const hex6 = text.substr(i + 2, 6);
        if (next === '#' && hex6.length === 6 && isHex(hex6)) {
            flush();
            style = { ...mcuEmptyStyle(), color: '#' + hex6.toUpperCase() };
            i += 7;
            continue;
        }
        if (next === 'x') {
            let hex = '';
            let j = i + 2;
            while (hex.length < 6 && j + 1 < text.length && prefixes.includes(text[j]) && isHex(text[j + 1])) {
                hex += text[j + 1];
                j += 2;
            }
            if (hex.length === 6) {
                flush();
                style = { ...mcuEmptyStyle(), color: '#' + hex.toUpperCase() };
                i = j - 1;
                continue;
            }
        }
        const color = MCU_COLORS.find(c => c.code === next);
        if (color) {
            flush();
            style = { ...mcuEmptyStyle(), color: color.hex, colorId: color.id };
            i += 1;
            continue;
        }
        const format = MCU_FORMATS.find(f => f.code === next);
        if (format) {
            flush();
            style = { ...style, [format.id]: true };
            i += 1;
            continue;
        }
        if (next === 'r') {
            flush();
            style = mcuEmptyStyle();
            i += 1;
            continue;
        }
        buffer += ch;
    }
    flush();
    return segments;
}

/** HTML-Vorschau (Text ist escaped, Farben stammen aus der Tabelle bzw. sind geprüfte Hex-Werte). */
function mcuSegmentsHtml(segments, defaultColor = '#FFFFFF') {
    return segments.map(seg => {
        const color = /^#[0-9A-F]{6}$/i.test(seg.color || '') ? seg.color : defaultColor;
        const classes = ['mcu-mc-seg'];
        if (seg.bold) classes.push('mc-bold');
        if (seg.italic) classes.push('mc-italic');
        if (seg.underlined) classes.push('mc-underlined');
        if (seg.strikethrough) classes.push('mc-strike');
        if (seg.obfuscated) classes.push('mc-obf');
        const text = escapeHtml(seg.text).replace(/\n/g, '<br>');
        return `<span class="${classes.join(' ')}" style="color:${color};text-shadow:2px 2px 0 ${mcuShadowColor(color)}" data-text="${escapeAttr(seg.text)}">${text}</span>`;
    }).join('');
}

/** §k-Text zufällig flackern lassen (wie im Spiel). Gibt eine Stopp-Funktion zurück. */
function mcuAnimateObfuscated(root) {
    const glyphs = 'ABCDEFGHJKLMNOPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz0123456789#$%&?@';
    const timer = setInterval(() => {
        root.querySelectorAll('.mc-obf').forEach(span => {
            const original = span.dataset.text || '';
            span.textContent = original.replace(/[^\s]/g, () => glyphs[Math.floor(Math.random() * glyphs.length)]);
        });
    }, 70);
    return () => clearInterval(timer);
}

function mcuSameColor(a, b) {
    return (a.color || null) === (b.color || null) && (a.colorId || null) === (b.colorId || null);
}

/** Abschnitte → Legacy-Text. hexStyle: 'ampersand' (&#RRGGBB) oder 'bungee' (&x&R&R…). */
function mcuToLegacy(segments, prefix = '&', hexStyle = 'bungee') {
    let out = '';
    let prev = mcuEmptyStyle();
    const colorCode = (seg) => {
        if (seg.colorId) return prefix + MCU_COLORS.find(c => c.id === seg.colorId).code;
        if (seg.color) {
            const hex = seg.color.slice(1).toLowerCase();
            if (hexStyle === 'ampersand') return `${prefix}#${hex}`;
            return prefix + 'x' + [...hex].map(c => prefix + c).join('');
        }
        return '';
    };
    for (const seg of segments) {
        const removedFormat = MCU_FORMAT_IDS.some(id => prev[id] && !seg[id]);
        if (!mcuSameColor(prev, seg) || removedFormat) {
            const code = colorCode(seg);
            out += code || (out ? prefix + 'r' : '');
            for (const format of MCU_FORMATS) if (seg[format.id]) out += prefix + format.code;
        } else {
            for (const format of MCU_FORMATS) if (seg[format.id] && !prev[format.id]) out += prefix + format.code;
        }
        out += seg.text;
        prev = seg;
    }
    return out;
}

/** Abschnitte → JSON-Textkomponente (für /tellraw, Schilder, Bücher). */
function mcuToJson(segments) {
    const parts = segments.map(seg => {
        const part = { text: seg.text };
        if (seg.colorId) part.color = seg.colorId;
        else if (seg.color) part.color = seg.color;
        for (const id of MCU_FORMAT_IDS) if (seg[id]) part[id] = true;
        return part;
    });
    if (parts.length === 1) return JSON.stringify(parts[0]);
    return JSON.stringify(['', ...parts]);
}

/** Abschnitte → MiniMessage (Paper, Velocity, viele Plugins). */
function mcuToMiniMessage(segments) {
    return segments.map(seg => {
        const open = [];
        const close = [];
        const color = seg.colorId || (seg.color ? seg.color.toLowerCase() : null);
        if (color) {
            open.push(`<${color}>`);
            close.unshift(`</${color}>`);
        }
        for (const format of MCU_FORMATS) {
            if (seg[format.id]) {
                open.push(`<${format.mini}>`);
                close.unshift(`</${format.mini}>`);
            }
        }
        const text = seg.text.replace(/\\/g, '\\\\').replace(/</g, '\\<').replace(/\n/g, '<newline>');
        return open.join('') + text + close.join('');
    }).join('');
}

/** MOTD für server.properties (§ als §, Zeilenumbruch als \n). */
function mcuToMotd(segments) {
    return mcuToLegacy(segments, '§', 'bungee').replace(/§/g, '\\u00A7').replace(/\n/g, '\\n');
}

function mcuHexToRgb(hex) {
    const value = parseInt(hex.replace('#', ''), 16);
    return [(value >> 16) & 255, (value >> 8) & 255, value & 255];
}

function mcuRgbToHex([r, g, b]) {
    return '#' + [r, g, b].map(v => Math.round(mcuClamp(v, 0, 255)).toString(16).padStart(2, '0')).join('').toUpperCase();
}
