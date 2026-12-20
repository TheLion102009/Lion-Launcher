/**
 * Lion Launcher – MC Utilities
 *
 * Werkzeuge rund um Minecraft (angelehnt an mcutils.com): Server, Skins & Capes, Text & Farben,
 * Items, Sounds und Kreatives. Items, Texturen und Sounds kommen aus den Spieldateien, die der
 * Launcher ohnehin geladen hat – es werden keine Mojang-Inhalte mitgeliefert.
 *
 * Nutzt globale Helfer aus app.js: invoke, showToast, escapeHtml, getUiPref/setUiPref,
 * iconFaceTile/iconFrameRect/drawIsoCube (Icon-Editor), addToSavedSkins, updateAvatarsFromSkinData.
 */

const MCU_CATEGORIES = [
    { id: 'server', label: 'Server', icon: 'bi-hdd-network' },
    { id: 'player', label: 'Spieler & Skins', icon: 'bi-person-badge' },
    { id: 'text', label: 'Text & Farben', icon: 'bi-type' },
    { id: 'world', label: 'Spiel & Welt', icon: 'bi-globe2' },
    { id: 'creative', label: 'Kreativ', icon: 'bi-stars' }
];

/** Alle Werkzeuge; jedes hat render(body, state) und gibt optional eine Aufräumfunktion zurück. */
const MCU_TOOLS = [];
/** Zustand je Werkzeug – bleibt beim Wechseln zwischen Werkzeugen erhalten. */
const mcuState = {};
let mcuInitialized = false;
let mcuActiveTool = null;
let mcuCleanup = null;
let mcuSuspended = false;

function mcuRegister(tool) {
    MCU_TOOLS.push(tool);
}

// ── Seite ───────────────────────────────────────────────────────────────────

/** Wird beim Öffnen der Seite aufgerufen (switchPage). */
function initMcUtils() {
    if (!mcuInitialized) {
        mcuInitialized = true;
        const search = document.getElementById('mcu-search');
        search?.addEventListener('input', () => mcuRenderToolList(search.value));
        search?.addEventListener('keydown', (e) => {
            if (e.key !== 'Enter') return;
            const first = document.querySelector('#mcu-tool-list .mcu-tool-btn[data-tool]:not([data-tool=""])');
            if (first) mcuOpenTool(first.dataset.tool);
        });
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
        mcuRenderToolList('');
        const saved = getUiPref('mcuTool');
        mcuOpenTool(MCU_TOOLS.some(t => t.id === saved) ? saved : null);
        return;
    }
    if (mcuSuspended) {
        mcuSuspended = false;
        mcuOpenTool(mcuActiveTool);
    }
}

/** Beim Verlassen der Seite: Animationen, Audio und 3D-Viewer stoppen. */
function suspendMcUtils() {
    if (!mcuInitialized || mcuSuspended) return;
    mcuSuspended = true;
    mcuRunCleanup();
}

function mcuRunCleanup() {
    if (typeof mcuCleanup === 'function') {
        try { mcuCleanup(); } catch (_e) { /* egal */ }
    }
    mcuCleanup = null;
}

function mcuMatchesQuery(tool, query) {
    if (!query) return true;
    return `${tool.name} ${tool.desc} ${tool.keywords || ''}`.toLowerCase().includes(query);
}

function mcuRenderToolList(rawQuery) {
    const list = document.getElementById('mcu-tool-list');
    if (!list) return;
    const query = (rawQuery || '').trim().toLowerCase();
    const parts = [];
    if (!query) {
        parts.push(`<button type="button" class="mcu-tool-btn ${mcuActiveTool ? '' : 'active'}" data-tool="">
            <i class="bi bi-grid-3x3-gap"></i><span>Übersicht</span></button>`);
    }
    let found = 0;
    for (const category of MCU_CATEGORIES) {
        const tools = MCU_TOOLS.filter(t => t.category === category.id && mcuMatchesQuery(t, query));
        if (!tools.length) continue;
        found += tools.length;
        parts.push(`<div class="mcu-cat">${escapeHtml(category.label)}</div>`);
        for (const tool of tools) {
            parts.push(`<button type="button" class="mcu-tool-btn ${tool.id === mcuActiveTool ? 'active' : ''}" data-tool="${tool.id}">
                <i class="bi ${tool.icon}"></i><span>${escapeHtml(tool.name)}</span></button>`);
        }
    }
    if (!found) parts.push('<div class="mcu-empty-small">Kein Werkzeug gefunden</div>');
    list.innerHTML = parts.join('');
    list.querySelectorAll('.mcu-tool-btn').forEach(btn => {
        btn.addEventListener('click', () => mcuOpenTool(btn.dataset.tool || null));
    });
}

function mcuOpenTool(id) {
    mcuRunCleanup();
    const tool = MCU_TOOLS.find(t => t.id === id) || null;
    mcuActiveTool = tool ? tool.id : null;
    setUiPref('mcuTool', mcuActiveTool || '');
    document.querySelectorAll('#mcu-tool-list .mcu-tool-btn').forEach(btn => {
        btn.classList.toggle('active', (btn.dataset.tool || null) === mcuActiveTool);
    });

    const panel = document.getElementById('mcu-panel');
    if (!panel) return;
    panel.scrollTop = 0;
    if (!tool) {
        mcuRenderOverview(panel);
        return;
    }
    panel.innerHTML = `
        <header class="mcu-panel-head">
            <div class="mcu-panel-icon"><i class="bi ${tool.icon}"></i></div>
            <div>
                <h2>${escapeHtml(tool.name)}</h2>
                <p>${escapeHtml(tool.desc)}</p>
            </div>
        </header>
        <div class="mcu-body"></div>`;
    const body = panel.querySelector('.mcu-body');
    mcuState[tool.id] = mcuState[tool.id] || {};
    try {
        mcuCleanup = tool.render(body, mcuState[tool.id]) || null;
    } catch (error) {
        console.error(error);
        body.innerHTML = `<div class="mcu-error">Werkzeug konnte nicht geladen werden: ${escapeHtml(String(error))}</div>`;
    }
}

function mcuRenderOverview(panel) {
    const sections = MCU_CATEGORIES.map(category => {
        const tools = MCU_TOOLS.filter(t => t.category === category.id);
        if (!tools.length) return '';
        return `
            <section class="mcu-overview-section">
                <h3><i class="bi ${category.icon}"></i> ${escapeHtml(category.label)}</h3>
                <div class="mcu-overview-grid">
                    ${tools.map(tool => `
                        <button type="button" class="mcu-overview-card" data-tool="${tool.id}">
                            <span class="mcu-overview-icon"><i class="bi ${tool.icon}"></i></span>
                            <span class="mcu-overview-text">
                                <strong>${escapeHtml(tool.name)}</strong>
                                <small>${escapeHtml(tool.desc)}</small>
                            </span>
                        </button>`).join('')}
                </div>
            </section>`;
    }).join('');
    panel.innerHTML = `
        <header class="mcu-panel-head">
            <div class="mcu-panel-icon"><i class="bi bi-tools"></i></div>
            <div>
                <h2>MC Utilities</h2>
                <p>${MCU_TOOLS.length} Werkzeuge für Server, Skins, Texte, Items und mehr – direkt im Launcher.</p>
            </div>
        </header>
        ${sections}`;
    panel.querySelectorAll('.mcu-overview-card').forEach(card => {
        card.addEventListener('click', () => mcuOpenTool(card.dataset.tool));
    });
}

// ── Allgemeine Helfer ───────────────────────────────────────────────────────

async function mcuCopy(text, label = 'Kopiert') {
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
    showToast(`${label} ✓`, 'success', 1600);
}

/** Speichern-Dialog: entweder Data-URL/Base64 (`dataUrl`) oder Text. */
async function mcuSave(fileName, { dataUrl = null, text = null } = {}) {
    try {
        const path = await invoke('mcutils_save_file', { fileName, dataBase64: dataUrl, text });
        if (path) showToast(`Gespeichert: ${path}`, 'success', 3500);
        return path;
    } catch (error) {
        showToast('Speichern fehlgeschlagen: ' + error, 'error', 4500);
        return null;
    }
}

/** Ausgabe-Block mit Kopieren-Knopf; Inhalt später per textContent setzen. */
function mcuOutput(id, label, { save = null } = {}) {
    return `
        <div class="mcu-output">
            <div class="mcu-output-head">
                <span>${escapeHtml(label)}</span>
                <div class="mcu-output-actions">
                    ${save ? `<button type="button" class="mcu-icon-btn" data-save="${id}" title="Als Datei speichern"><i class="bi bi-download"></i></button>` : ''}
                    <button type="button" class="mcu-icon-btn" data-copy="${id}" title="Kopieren"><i class="bi bi-clipboard"></i></button>
                </div>
            </div>
            <pre id="${id}" class="mcu-code"></pre>
        </div>`;
}

function mcuClamp(value, min, max) {
    return Math.min(max, Math.max(min, value));
}

function mcuSpinner(text = 'Lädt...') {
    return `<div class="mcu-loading"><div class="spinner"></div><span>${escapeHtml(text)}</span></div>`;
}

/** Bild aus einer URL/Data-URL laden. */
function mcuLoadImage(src) {
    return new Promise((resolve, reject) => {
        const img = new Image();
        img.onload = () => resolve(img);
        img.onerror = () => reject(new Error('Bild konnte nicht geladen werden'));
        img.src = src;
    });
}

/** Datei (Input/Drop) als Data-URL lesen. */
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
    const lang = typeof currentLanguage === 'string' ? currentLanguage : 'en';
    return map[lang] || 'en_us';
}

/** Kleiner skinview3d-Viewer für Vorschauen (Skin-/Cape-Stealer, Skin-Editor). */
function mcuCreateSkinViewer(canvas, width, height) {
    if (typeof skinview3d === 'undefined') return null;
    try {
        const viewer = new skinview3d.SkinViewer({ canvas, width, height });
        viewer.animation = new skinview3d.IdleAnimation();
        viewer.animation.speed = 0.5;
        viewer.controls.enableZoom = false;
        viewer.controls.enablePan = false;
        return viewer;
    } catch (error) {
        console.warn('skinview3d nicht verfügbar', error);
        return null;
    }
}

// ── Minecraft-Farben und Formatierung ───────────────────────────────────────

const MCU_COLORS = [
    { code: '0', id: 'black', label: 'Schwarz', hex: '#000000' },
    { code: '1', id: 'dark_blue', label: 'Dunkelblau', hex: '#0000AA' },
    { code: '2', id: 'dark_green', label: 'Dunkelgrün', hex: '#00AA00' },
    { code: '3', id: 'dark_aqua', label: 'Dunkeltürkis', hex: '#00AAAA' },
    { code: '4', id: 'dark_red', label: 'Dunkelrot', hex: '#AA0000' },
    { code: '5', id: 'dark_purple', label: 'Lila', hex: '#AA00AA' },
    { code: '6', id: 'gold', label: 'Gold', hex: '#FFAA00' },
    { code: '7', id: 'gray', label: 'Grau', hex: '#AAAAAA' },
    { code: '8', id: 'dark_gray', label: 'Dunkelgrau', hex: '#555555' },
    { code: '9', id: 'blue', label: 'Blau', hex: '#5555FF' },
    { code: 'a', id: 'green', label: 'Grün', hex: '#55FF55' },
    { code: 'b', id: 'aqua', label: 'Türkis', hex: '#55FFFF' },
    { code: 'c', id: 'red', label: 'Rot', hex: '#FF5555' },
    { code: 'd', id: 'light_purple', label: 'Pink', hex: '#FF55FF' },
    { code: 'e', id: 'yellow', label: 'Gelb', hex: '#FFFF55' },
    { code: 'f', id: 'white', label: 'Weiß', hex: '#FFFFFF' }
];

const MCU_FORMATS = [
    { code: 'k', id: 'obfuscated', label: 'Verschleiert', mini: 'obf' },
    { code: 'l', id: 'bold', label: 'Fett', mini: 'b' },
    { code: 'm', id: 'strikethrough', label: 'Durchgestrichen', mini: 'st' },
    { code: 'n', id: 'underlined', label: 'Unterstrichen', mini: 'u' },
    { code: 'o', id: 'italic', label: 'Kursiv', mini: 'i' }
];

const MCU_FORMAT_IDS = MCU_FORMATS.map(f => f.id);

/** Schatten wie im Spiel: Textfarbe auf ein Viertel abgedunkelt. */
function mcuShadowColor(hex) {
    const value = parseInt(hex.slice(1), 16);
    const r = ((value >> 16) & 255) >> 2;
    const g = ((value >> 8) & 255) >> 2;
    const b = (value & 255) >> 2;
    return `rgb(${r}, ${g}, ${b})`;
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
        // &#RRGGBB
        if (next === '#' && isHex(text.substr(i + 2, 6)) && text.substr(i + 2, 6).length === 6) {
            flush();
            style = { ...mcuEmptyStyle(), color: '#' + text.substr(i + 2, 6).toUpperCase() };
            i += 7;
            continue;
        }
        // &x&R&R&G&G&B&B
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

/**
 * Abschnitte → Legacy-Text. `hexStyle`: 'ampersand' (&#RRGGBB), 'bungee' (&x&R&R…),
 * Präfix `prefix` ist & oder §.
 */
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

function mcuGoToPage(page) {
    if (typeof navigateToPage === 'function') navigateToPage(page);
    else switchPage(page);
}

// ════════════════════════════════════════════════════════════════════════════
// Server
// ════════════════════════════════════════════════════════════════════════════

mcuRegister({
    id: 'server-info',
    category: 'server',
    icon: 'bi-broadcast',
    name: 'Server-Info',
    desc: 'Status, Version, MOTD, Spieler und Plugins eines Java- oder Bedrock-Servers abfragen.',
    keywords: 'status ping motd online check bedrock query',
    render(body, state) {
        state.address = state.address || 'mc.lion-craft.net';
        state.edition = state.edition || 'java';
        body.innerHTML = `
            <div class="mcu-card">
                <div class="mcu-row">
                    <input type="text" class="mcu-input mcu-grow" id="mcu-si-address" placeholder="Serveradresse, z. B. mc.lion-craft.net" spellcheck="false">
                    <div class="mcu-segmented" id="mcu-si-edition">
                        <button type="button" data-value="java">Java</button>
                        <button type="button" data-value="bedrock">Bedrock</button>
                    </div>
                    <button type="button" class="mcu-btn mcu-btn-primary" id="mcu-si-go"><i class="bi bi-search"></i> Abfragen</button>
                </div>
                <div class="mcu-chips">
                    <span class="mcu-muted">Schnellwahl:</span>
                    <button type="button" class="mcu-chip" data-address="mc.lion-craft.net">LionCraft</button>
                    <button type="button" class="mcu-chip" data-address="hypixel.net">Hypixel</button>
                    <button type="button" class="mcu-chip" data-address="play.cubecraft.net">CubeCraft</button>
                    <button type="button" class="mcu-chip" data-address="gommehd.net">GommeHD</button>
                </div>
            </div>
            <div id="mcu-si-result"></div>`;
        const input = body.querySelector('#mcu-si-address');
        const result = body.querySelector('#mcu-si-result');
        input.value = state.address;
        const edition = body.querySelector('#mcu-si-edition');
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
            result.innerHTML = mcuSpinner('Frage Server ab...');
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
});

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
                    <strong>${escapeHtml(address)} ist offline oder nicht erreichbar</strong>
                    <p class="mcu-muted">${reason ? escapeHtml(reason) : 'Prüfe Adresse, Port und ob der Server läuft. Bedrock-Server bitte mit „Bedrock“ abfragen.'}</p>
                </div>
            </div>`;
    }
    const icon = typeof data.icon === 'string' && data.icon.startsWith('data:image/png;base64,') ? data.icon : null;
    const online = Number(data.players?.online) || 0;
    const max = Number(data.players?.max) || 0;
    const version = data.protocol?.name || data.version || '–';
    const versionHtml = mcuSegmentsHtml(mcuParseLegacy(String(version), '§'), '#AAAAAA');
    const rows = [
        ['Adresse', `${escapeHtml(data.ip || '–')}:${escapeHtml(String(data.port ?? ''))}`],
        ['Hostname', escapeHtml(data.hostname || address)],
        ['Version', escapeHtml(String(data.version || '–'))],
        ['Protokoll', data.protocol?.version != null ? escapeHtml(String(data.protocol.version)) : '–'],
        ['Software', escapeHtml(String(data.software || (edition === 'bedrock' ? 'Bedrock' : '–')))],
        ['Spieler', `${online} / ${max}`],
        ['SRV-Eintrag', data.debug?.srv ? 'Ja' : 'Nein'],
        ['Query aktiv', data.debug?.query ? 'Ja' : 'Nein']
    ];
    if (edition === 'bedrock') {
        if (data.gamemode) rows.push(['Spielmodus', escapeHtml(String(data.gamemode))]);
        if (data.map?.clean) rows.push(['Welt', escapeHtml(String(data.map.clean))]);
    }
    if (data.eula_blocked) rows.push(['EULA', '<span class="mcu-bad">Von Mojang gesperrt</span>']);

    const players = Array.isArray(data.players?.list) ? data.players.list : [];
    const plugins = Array.isArray(data.plugins) ? data.plugins : [];
    const mods = Array.isArray(data.mods) ? data.mods : [];
    const listHtml = (items) => items.slice(0, 200).map(item => {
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
            <div class="mcu-kv">${rows.map(([k, v]) => `<div><span>${k}</span><strong>${v}</strong></div>`).join('')}</div>
            <div class="mcu-row mcu-row-end">
                <button type="button" class="mcu-btn" data-copy-text="${escapeAttr(address)}"><i class="bi bi-clipboard"></i> Adresse kopieren</button>
            </div>
        </div>
        ${players.length ? `<div class="mcu-card"><h4>Spieler online (Auszug)</h4><div class="mcu-tags">${listHtml(players)}</div></div>` : ''}
        ${plugins.length ? `<div class="mcu-card"><h4>Plugins (${plugins.length})</h4><div class="mcu-tags">${listHtml(plugins)}</div></div>` : ''}
        ${mods.length ? `<div class="mcu-card"><h4>Mods (${mods.length})</h4><div class="mcu-tags">${listHtml(mods)}</div></div>` : ''}`;
}

const MCU_JAR_SOFTWARE = [
    { id: 'paper', name: 'Paper', desc: 'Schnell und stabil, unterstützt Bukkit/Spigot-Plugins. Für die meisten Server die beste Wahl.' },
    { id: 'purpur', name: 'Purpur', desc: 'Basiert auf Paper, mit vielen zusätzlichen Einstellungen für Gameplay und Performance.' },
    { id: 'vanilla', name: 'Vanilla', desc: 'Der offizielle Server von Mojang – ohne Plugins oder Mods.' },
    { id: 'fabric', name: 'Fabric', desc: 'Leichter Mod-Loader. Mods kommen in den Ordner „mods“.' },
    { id: 'folia', name: 'Folia', desc: 'Paper mit Multithreading nach Regionen. Für sehr große Server; viele Plugins laufen nicht.' }
];

mcuRegister({
    id: 'server-jars',
    category: 'server',
    icon: 'bi-box-seam',
    name: 'Server-JARs',
    desc: 'Server-Software (Paper, Purpur, Vanilla, Fabric, Folia) für jede Version herunterladen.',
    keywords: 'download jar paper spigot purpur vanilla fabric folia server software',
    render(body, state) {
        state.software = state.software || 'paper';
        body.innerHTML = `
            <div class="mcu-software-grid">
                ${MCU_JAR_SOFTWARE.map(sw => `
                    <button type="button" class="mcu-software" data-software="${sw.id}">
                        <strong>${sw.name}</strong>
                        <small>${escapeHtml(sw.desc)}</small>
                    </button>`).join('')}
            </div>
            <div class="mcu-card">
                <div class="mcu-row">
                    <label class="mcu-label" for="mcu-jar-version">Minecraft-Version</label>
                    <select id="mcu-jar-version" class="mcu-input mcu-grow"><option>Lädt...</option></select>
                    <button type="button" class="mcu-btn mcu-btn-primary" id="mcu-jar-download" disabled><i class="bi bi-download"></i> JAR herunterladen</button>
                </div>
                <p class="mcu-muted" id="mcu-jar-hint"></p>
            </div>
            <div class="mcu-card mcu-tip">
                <i class="bi bi-lightbulb"></i>
                <div>
                    <strong>Server lieber direkt im Launcher?</strong>
                    <p class="mcu-muted">Unter „Lokale Server“ richtet der Launcher Server inklusive Forge, NeoForge und Quilt automatisch ein und startet sie per Klick.</p>
                </div>
                <button type="button" class="mcu-btn" id="mcu-jar-hub">Lokale Server öffnen</button>
            </div>`;
        const select = body.querySelector('#mcu-jar-version');
        const downloadBtn = body.querySelector('#mcu-jar-download');
        const hint = body.querySelector('#mcu-jar-hint');
        let loadId = 0;

        const load = async () => {
            body.querySelectorAll('.mcu-software').forEach(b => b.classList.toggle('active', b.dataset.software === state.software));
            const id = ++loadId;
            select.innerHTML = '<option>Lädt...</option>';
            downloadBtn.disabled = true;
            hint.textContent = '';
            try {
                const versions = await invoke('get_server_software_versions', { software: state.software });
                if (id !== loadId) return;
                select.innerHTML = versions.map(v => `<option value="${escapeAttr(v)}">${escapeHtml(v)}</option>`).join('');
                if (state.version && versions.includes(state.version)) select.value = state.version;
                downloadBtn.disabled = !versions.length;
                hint.textContent = versions.length ? `${versions.length} Versionen verfügbar – geladen wird jeweils der neueste Build.` : 'Keine Versionen gefunden.';
            } catch (error) {
                if (id !== loadId) return;
                select.innerHTML = '';
                hint.textContent = 'Versionen konnten nicht geladen werden: ' + error;
            }
        };
        body.querySelectorAll('.mcu-software').forEach(btn => btn.addEventListener('click', () => {
            state.software = btn.dataset.software;
            load();
        }));
        select.addEventListener('change', () => { state.version = select.value; });
        downloadBtn.addEventListener('click', async () => {
            const version = select.value;
            if (!version) return;
            downloadBtn.disabled = true;
            const original = downloadBtn.innerHTML;
            downloadBtn.innerHTML = '<span class="mcu-btn-spinner"></span> Lädt herunter...';
            try {
                const path = await invoke('mcutils_download_server_jar', { software: state.software, version });
                if (path) showToast(`Server-JAR gespeichert: ${path}`, 'success', 4500);
            } catch (error) {
                showToast('Download fehlgeschlagen: ' + error, 'error', 5000);
            } finally {
                downloadBtn.innerHTML = original;
                downloadBtn.disabled = false;
            }
        });
        body.querySelector('#mcu-jar-hub').addEventListener('click', () => mcuGoToPage('servers-hub'));
        load();
        return () => { loadId++; };
    }
});

// Aikar's Flags (https://docs.papermc.io/paper/aikars-flags) – ab 12 GB andere Werte
function mcuAikarFlags(ramGb) {
    const big = ramGb >= 12;
    return [
        '-XX:+UseG1GC', '-XX:+ParallelRefProcEnabled', '-XX:MaxGCPauseMillis=200',
        '-XX:+UnlockExperimentalVMOptions', '-XX:+DisableExplicitGC', '-XX:+AlwaysPreTouch',
        `-XX:G1NewSizePercent=${big ? 40 : 30}`, `-XX:G1MaxNewSizePercent=${big ? 50 : 40}`,
        `-XX:G1HeapRegionSize=${big ? '16M' : '8M'}`, `-XX:G1ReservePercent=${big ? 15 : 20}`,
        '-XX:G1HeapWastePercent=5', '-XX:G1MixedGCCountTarget=4',
        `-XX:InitiatingHeapOccupancyPercent=${big ? 20 : 15}`, '-XX:G1MixedGCLiveThresholdPercent=90',
        '-XX:G1RSetUpdatingPauseIntervalPercent=5', '-XX:SurvivorRatio=32', '-XX:+PerfDisableSharedMem',
        '-XX:MaxTenuringThreshold=1', '-Dusing.aikars.flags=https://mcflags.emc.gs', '-Daikars.new.flags=true'
    ];
}

function mcuStartScript(state) {
    const ram = `${state.ram}G`;
    const jar = (state.jar || 'server.jar').trim();
    const java = (state.java || 'java').trim();
    const quote = (value) => /\s/.test(value) ? `"${value}"` : value;
    const args = [`-Xms${ram}`, `-Xmx${ram}`, ...(state.aikar ? mcuAikarFlags(state.ram) : []), '-jar', quote(jar)];
    if (!state.gui) args.push('nogui');
    const command = `${quote(java)} ${args.join(' ')}`;
    if (state.os === 'windows') {
        const lines = ['@echo off', `title ${state.title || 'Minecraft Server'}`, 'cd /d "%~dp0"'];
        if (state.restart) {
            lines.push(':start', command, 'echo.', 'echo Server wurde beendet. Neustart in 10 Sekunden - zum Abbrechen Strg+C druecken.', 'timeout /t 10', 'goto start');
        } else {
            lines.push(command, 'pause');
        }
        return lines.join('\r\n') + '\r\n';
    }
    const lines = ['#!/usr/bin/env bash', '# Minecraft-Server starten (ausführbar machen: chmod +x start.sh)', 'cd "$(dirname "$0")"', ''];
    if (state.restart) {
        lines.push('while true; do', `    ${command}`, '    echo "Server wurde beendet. Neustart in 10 Sekunden – zum Abbrechen Strg+C drücken."', '    sleep 10', 'done');
    } else {
        lines.push(command);
    }
    return lines.join('\n') + '\n';
}

mcuRegister({
    id: 'start-file',
    category: 'server',
    icon: 'bi-file-earmark-code',
    name: 'Startdatei-Generator',
    desc: 'start.bat / start.sh mit RAM, Aikar-Flags und automatischem Neustart erstellen.',
    keywords: 'start bat sh script aikar flags jvm ram batch',
    render(body, state) {
        Object.assign(state, { os: state.os || (navigator.userAgent.includes('Windows') ? 'windows' : 'linux') }, {
            jar: state.jar ?? 'server.jar', ram: state.ram || 4, java: state.java ?? 'java',
            aikar: state.aikar ?? true, gui: state.gui ?? false, restart: state.restart ?? true
        });
        body.innerHTML = `
            <div class="mcu-card">
                <div class="mcu-form-grid">
                    <label class="mcu-label">System</label>
                    <div class="mcu-segmented" id="mcu-sf-os">
                        <button type="button" data-value="windows"><i class="bi bi-windows"></i> Windows (.bat)</button>
                        <button type="button" data-value="linux"><i class="bi bi-ubuntu"></i> Linux / macOS (.sh)</button>
                    </div>
                    <label class="mcu-label" for="mcu-sf-jar">JAR-Datei</label>
                    <input type="text" class="mcu-input" id="mcu-sf-jar" spellcheck="false">
                    <label class="mcu-label" for="mcu-sf-ram">Arbeitsspeicher</label>
                    <div class="mcu-row"><input type="range" id="mcu-sf-ram" min="1" max="32" step="1" class="mcu-grow"><strong id="mcu-sf-ram-label" class="mcu-value"></strong></div>
                    <label class="mcu-label" for="mcu-sf-java">Java-Befehl</label>
                    <input type="text" class="mcu-input" id="mcu-sf-java" spellcheck="false" placeholder="java oder Pfad zu java">
                </div>
                <div class="mcu-checks">
                    <label><input type="checkbox" id="mcu-sf-aikar"> Aikar-Flags (empfohlen für Paper/Purpur)</label>
                    <label><input type="checkbox" id="mcu-sf-restart"> Nach Absturz/Stopp automatisch neu starten</label>
                    <label><input type="checkbox" id="mcu-sf-gui"> Server-Fenster (GUI) anzeigen</label>
                </div>
            </div>
            ${mcuOutput('mcu-sf-output', 'Startdatei', { save: true })}
            <p class="mcu-muted">Die Datei in den Server-Ordner neben die JAR legen. Beim ersten Start muss in der <code>eula.txt</code> <code>eula=true</code> gesetzt werden.</p>`;
        const output = body.querySelector('#mcu-sf-output');
        const ramInput = body.querySelector('#mcu-sf-ram');
        const os = body.querySelector('#mcu-sf-os');
        const update = () => {
            os.querySelectorAll('button').forEach(b => b.classList.toggle('active', b.dataset.value === state.os));
            body.querySelector('#mcu-sf-ram-label').textContent = `${state.ram} GB`;
            output.textContent = mcuStartScript(state);
        };
        os.addEventListener('click', (e) => {
            const btn = e.target.closest('button');
            if (btn) { state.os = btn.dataset.value; update(); }
        });
        const bind = (id, key, kind = 'text') => {
            const el = body.querySelector(id);
            if (kind === 'check') el.checked = !!state[key];
            else el.value = state[key];
            el.addEventListener('input', () => {
                state[key] = kind === 'check' ? el.checked : kind === 'number' ? Number(el.value) : el.value;
                update();
            });
        };
        bind('#mcu-sf-jar', 'jar');
        bind('#mcu-sf-ram', 'ram', 'number');
        bind('#mcu-sf-java', 'java');
        bind('#mcu-sf-aikar', 'aikar', 'check');
        bind('#mcu-sf-restart', 'restart', 'check');
        bind('#mcu-sf-gui', 'gui', 'check');
        ramInput.value = state.ram;
        body.querySelector('[data-save="mcu-sf-output"]').addEventListener('click', () => {
            mcuSave(state.os === 'windows' ? 'start.bat' : 'start.sh', { text: mcuStartScript(state) });
        });
        update();
    }
});

const MCU_RAM_TYPES = [
    { id: 'vanilla', name: 'Vanilla', addons: null, base: 1.0, player: 0.1, addon: 0 },
    { id: 'paper', name: 'Paper / Spigot / Purpur', addons: 'Plugins', base: 1.0, player: 0.075, addon: 0.03 },
    { id: 'fabric', name: 'Fabric / Quilt (Mods)', addons: 'Mods', base: 2.0, player: 0.12, addon: 0.03 },
    { id: 'forge', name: 'Forge / NeoForge (Modpack)', addons: 'Mods', base: 3.0, player: 0.15, addon: 0.04 }
];

function mcuEstimateRam(state) {
    const type = MCU_RAM_TYPES.find(t => t.id === state.type) || MCU_RAM_TYPES[1];
    const viewFactor = Math.max(0.6, 1 + (state.view - 10) * 0.06);
    const base = type.base;
    const players = state.players * type.player * viewFactor;
    const addons = type.addons ? state.addons * type.addon : 0;
    const total = base + players + addons;
    const recommended = Math.max(2, Math.ceil(total * 2) / 2);
    const minimum = Math.max(1, Math.floor(total * 0.75 * 2) / 2);
    return { type, base, players, addons, total, recommended, minimum };
}

mcuRegister({
    id: 'ram-calculator',
    category: 'server',
    icon: 'bi-memory',
    name: 'RAM-Rechner',
    desc: 'Schätzt, wie viel Arbeitsspeicher dein Server für Spieler, Plugins und Mods braucht.',
    keywords: 'ram memory speicher arbeitsspeicher xmx gb rechner',
    render(body, state) {
        Object.assign(state, { type: state.type || 'paper', players: state.players ?? 10, addons: state.addons ?? 15, view: state.view ?? 10 });
        body.innerHTML = `
            <div class="mcu-card">
                <div class="mcu-software-grid mcu-software-grid-small">
                    ${MCU_RAM_TYPES.map(t => `<button type="button" class="mcu-software" data-type="${t.id}"><strong>${escapeHtml(t.name)}</strong></button>`).join('')}
                </div>
                <div class="mcu-form-grid">
                    <label class="mcu-label" for="mcu-ram-players">Spieler gleichzeitig</label>
                    <div class="mcu-row"><input type="range" id="mcu-ram-players" min="1" max="200" class="mcu-grow"><strong class="mcu-value" id="mcu-ram-players-label"></strong></div>
                    <label class="mcu-label" for="mcu-ram-addons" id="mcu-ram-addons-title">Plugins</label>
                    <div class="mcu-row" id="mcu-ram-addons-row"><input type="range" id="mcu-ram-addons" min="0" max="400" class="mcu-grow"><strong class="mcu-value" id="mcu-ram-addons-label"></strong></div>
                    <label class="mcu-label" for="mcu-ram-view">Sichtweite (Chunks)</label>
                    <div class="mcu-row"><input type="range" id="mcu-ram-view" min="2" max="32" class="mcu-grow"><strong class="mcu-value" id="mcu-ram-view-label"></strong></div>
                </div>
            </div>
            <div class="mcu-card mcu-ram-result">
                <div class="mcu-ram-big"><span id="mcu-ram-value"></span><small>empfohlen</small></div>
                <div class="mcu-ram-details">
                    <div class="mcu-ram-bar" id="mcu-ram-bar"></div>
                    <div class="mcu-ram-legend" id="mcu-ram-legend"></div>
                    <p class="mcu-muted" id="mcu-ram-min"></p>
                </div>
            </div>
            <div class="mcu-card">
                <ul class="mcu-list">
                    <li>Mehr RAM ist nicht automatisch besser: Ein zu großer Speicher verlängert die Pausen der Garbage Collection.</li>
                    <li>Lass dem Betriebssystem mindestens 1–2 GB frei – bei Hostern zählt der gebuchte Speicher.</li>
                    <li>Große Welten vorab generieren (z. B. mit Chunky) spart im Betrieb deutlich Leistung.</li>
                </ul>
                <div class="mcu-row mcu-row-end"><button type="button" class="mcu-btn mcu-btn-primary" id="mcu-ram-start"><i class="bi bi-file-earmark-code"></i> Startdatei mit diesem Wert erstellen</button></div>
            </div>`;
        const colors = { base: '#6c8cff', players: '#ffb347', addons: '#4fd28b' };
        const update = () => {
            const r = mcuEstimateRam(state);
            body.querySelectorAll('[data-type]').forEach(b => b.classList.toggle('active', b.dataset.type === state.type));
            body.querySelector('#mcu-ram-players-label').textContent = state.players;
            body.querySelector('#mcu-ram-addons-label').textContent = state.addons;
            body.querySelector('#mcu-ram-view-label').textContent = state.view;
            body.querySelector('#mcu-ram-addons-title').textContent = r.type.addons || 'Plugins/Mods';
            body.querySelector('#mcu-ram-addons-title').style.display = r.type.addons ? '' : 'none';
            body.querySelector('#mcu-ram-addons-row').style.display = r.type.addons ? '' : 'none';
            body.querySelector('#mcu-ram-value').textContent = `${r.recommended.toLocaleString('de-DE')} GB`;
            const parts = [['Basis', r.base, colors.base], ['Spieler & Sichtweite', r.players, colors.players]];
            if (r.type.addons) parts.push([r.type.addons, r.addons, colors.addons]);
            body.querySelector('#mcu-ram-bar').innerHTML = parts.map(([, v, c]) => `<span style="flex:${Math.max(v, 0.01)};background:${c}"></span>`).join('');
            body.querySelector('#mcu-ram-legend').innerHTML = parts.map(([label, v, c]) => `<span><i style="background:${c}"></i>${escapeHtml(label)}: ${v.toFixed(1)} GB</span>`).join('');
            body.querySelector('#mcu-ram-min').textContent = `Minimum etwa ${r.minimum.toLocaleString('de-DE')} GB – darunter drohen Lags und Abstürze.`;
        };
        body.querySelectorAll('[data-type]').forEach(b => b.addEventListener('click', () => { state.type = b.dataset.type; update(); }));
        for (const key of ['players', 'addons', 'view']) {
            const input = body.querySelector(`#mcu-ram-${key}`);
            input.value = state[key];
            input.addEventListener('input', () => { state[key] = Number(input.value); update(); });
        }
        body.querySelector('#mcu-ram-start').addEventListener('click', () => {
            mcuState['start-file'] = mcuState['start-file'] || {};
            mcuState['start-file'].ram = Math.ceil(mcuEstimateRam(state).recommended);
            mcuOpenTool('start-file');
        });
        update();
    }
});

mcuRegister({
    id: 'server-icon',
    category: 'server',
    icon: 'bi-image',
    name: 'Server-Icon-Konverter',
    desc: 'Beliebiges Bild zuschneiden und als 64×64 server-icon.png speichern.',
    keywords: 'icon favicon server-icon.png 64 bild konvertieren',
    render(body, state) {
        state.zoom = state.zoom || 1;
        state.offsetX = state.offsetX || 0;
        state.offsetY = state.offsetY || 0;
        state.smooth = state.smooth ?? true;
        body.innerHTML = `
            <div class="mcu-icon-layout">
                <div class="mcu-card mcu-center">
                    <div class="mcu-dropzone" id="mcu-ic-drop">
                        <canvas id="mcu-ic-crop" width="256" height="256"></canvas>
                        <div class="mcu-dropzone-hint" id="mcu-ic-hint"><i class="bi bi-cloud-arrow-up"></i><span>Bild hierher ziehen oder auswählen</span></div>
                    </div>
                    <input type="file" id="mcu-ic-file" accept="image/*" hidden>
                    <div class="mcu-row">
                        <button type="button" class="mcu-btn" id="mcu-ic-pick"><i class="bi bi-folder2-open"></i> Bild auswählen</button>
                        <label class="mcu-label" for="mcu-ic-zoom">Zoom</label>
                        <input type="range" id="mcu-ic-zoom" min="1" max="5" step="0.05" class="mcu-grow">
                    </div>
                    <p class="mcu-muted">Ziehen verschiebt den Ausschnitt, Mausrad zoomt.</p>
                </div>
                <div class="mcu-card">
                    <h4>Vorschau</h4>
                    <div class="mcu-server-entry mcu-server-entry-small">
                        <div class="mcu-server-icon"><canvas id="mcu-ic-out" width="64" height="64"></canvas></div>
                        <div class="mcu-server-main">
                            <div class="mcu-server-top"><span class="mcu-server-name">Mein Server</span><span class="mcu-server-players">12<span>/</span>50 <i class="bi bi-reception-4"></i></span></div>
                            <div class="mcu-mc-text mcu-motd"><span style="color:#AAAAAA">A Minecraft Server</span></div>
                        </div>
                    </div>
                    <label class="mcu-check"><input type="checkbox" id="mcu-ic-smooth"> Weich skalieren (aus = Pixel-Look)</label>
                    <div class="mcu-row">
                        <button type="button" class="mcu-btn mcu-btn-primary" id="mcu-ic-save" disabled><i class="bi bi-download"></i> server-icon.png speichern</button>
                    </div>
                    <p class="mcu-muted">Die Datei in den Server-Ordner neben <code>server.properties</code> legen und den Server neu starten.</p>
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
                showToast('Bitte eine Bilddatei wählen', 'warning', 2500);
                return;
            }
            try {
                state.src = await mcuReadFile(file);
                state.zoom = 1; state.offsetX = 0; state.offsetY = 0;
                zoom.value = 1;
                img = await mcuLoadImage(state.src);
                render();
            } catch (error) {
                showToast('Bild konnte nicht geladen werden: ' + error, 'error', 3500);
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
});

// ════════════════════════════════════════════════════════════════════════════
// Spieler & Skins
// ════════════════════════════════════════════════════════════════════════════

/** Skin auf den aktiven Microsoft-Account hochladen (wie auf der Skins-Seite). */
async function mcuApplySkin(dataUrl, slim, name = 'Skin', uuid = null) {
    if (typeof activeAccount === 'undefined' || !activeAccount || !activeAccount.is_microsoft) {
        showToast('Skins können nur mit einem Microsoft-Account geändert werden', 'error', 3500);
        return false;
    }
    try {
        showToast('Skin wird übernommen...', 'info', 4000);
        await invoke('upload_skin_file', { skinData: dataUrl.split(',')[1], variant: slim ? 'slim' : 'classic' });
        showToast('Skin übernommen! 🎉', 'success', 3000);
        if (typeof addToSavedSkins === 'function') addToSavedSkins(name, uuid || activeAccount.uuid, dataUrl);
        if (typeof updateAvatarsFromSkinData === 'function') updateAvatarsFromSkinData(dataUrl);
        return true;
    } catch (error) {
        showToast('Skin konnte nicht übernommen werden: ' + error, 'error', 5000);
        return false;
    }
}

/** Gemeinsame Suche für Skin- und Cape-Stealer. */
function mcuPlayerSearchHtml(prefix, placeholder) {
    return `
        <div class="mcu-card">
            <div class="mcu-row">
                <input type="text" class="mcu-input mcu-grow" id="${prefix}-query" placeholder="${escapeAttr(placeholder)}" spellcheck="false" maxlength="36">
                <button type="button" class="mcu-btn mcu-btn-primary" id="${prefix}-go"><i class="bi bi-search"></i> Suchen</button>
            </div>
        </div>
        <div id="${prefix}-result"></div>`;
}

function mcuBindPlayerSearch(body, prefix, state, onResult) {
    const input = body.querySelector(`#${prefix}-query`);
    const result = body.querySelector(`#${prefix}-result`);
    input.value = state.query || '';
    let requestId = 0;
    const search = async () => {
        const query = input.value.trim();
        if (!query) return;
        state.query = query;
        const id = ++requestId;
        result.innerHTML = mcuSpinner('Suche Spieler...');
        try {
            const profile = await invoke('mcutils_player_profile', { query });
            if (id !== requestId) return;
            state.profile = profile;
            onResult(result, profile);
        } catch (error) {
            if (id !== requestId) return;
            state.profile = null;
            result.innerHTML = `<div class="mcu-error">${escapeHtml(String(error))}</div>`;
        }
    };
    body.querySelector(`#${prefix}-go`).addEventListener('click', search);
    input.addEventListener('keydown', (e) => { if (e.key === 'Enter') search(); });
    if (state.profile) onResult(result, state.profile);
    return () => { requestId++; };
}

mcuRegister({
    id: 'skin-stealer',
    category: 'player',
    icon: 'bi-person-bounding-box',
    name: 'Skin-Stealer',
    desc: 'Skin eines beliebigen Spielers ansehen, speichern, übernehmen oder im Editor bearbeiten.',
    keywords: 'skin download steal player spieler kopf head uuid',
    render(body, state) {
        body.innerHTML = mcuPlayerSearchHtml('mcu-ss', 'Spielername oder UUID');
        let viewer = null;
        const disposeViewer = () => { viewer?.dispose(); viewer = null; };
        const stopSearch = mcuBindPlayerSearch(body, 'mcu-ss', state, (result, profile) => {
            disposeViewer();
            if (!profile.skin) {
                result.innerHTML = `<div class="mcu-error">${escapeHtml(profile.name)} hat keinen eigenen Skin (Standard-Skin).</div>`;
                return;
            }
            result.innerHTML = `
                <div class="mcu-player-layout">
                    <div class="mcu-card mcu-viewer-card"><canvas id="mcu-ss-canvas"></canvas></div>
                    <div class="mcu-card">
                        <div class="mcu-player-head">
                            <img src="${profile.skin}" alt="" class="mcu-skin-flat">
                            <div>
                                <h3>${escapeHtml(profile.name)}</h3>
                                <p class="mcu-muted">Modell: ${profile.slim ? 'Slim (Alex)' : 'Classic (Steve)'}</p>
                            </div>
                        </div>
                        <div class="mcu-kv">
                            <div><span>UUID</span><strong class="mcu-mono" data-copy-text="${escapeAttr(profile.uuid)}" title="Kopieren">${escapeHtml(profile.uuid)}</strong></div>
                        </div>
                        <div class="mcu-actions">
                            <button type="button" class="mcu-btn mcu-btn-primary" id="mcu-ss-apply"><i class="bi bi-person-check"></i> Als meinen Skin übernehmen</button>
                            <button type="button" class="mcu-btn" id="mcu-ss-edit"><i class="bi bi-brush"></i> Im Skin-Editor bearbeiten</button>
                            <button type="button" class="mcu-btn" id="mcu-ss-save"><i class="bi bi-download"></i> PNG speichern</button>
                        </div>
                        <h4>Kopf als Item</h4>
                        <div class="mcu-command" data-copy-text="${escapeAttr(`/give @p minecraft:player_head[minecraft:profile={name:"${profile.name}"}]`)}">
                            <code>/give @p minecraft:player_head[minecraft:profile={name:"${escapeHtml(profile.name)}"}]</code><i class="bi bi-clipboard"></i>
                        </div>
                        <div class="mcu-command" data-copy-text="${escapeAttr(`/give @p minecraft:player_head{SkullOwner:"${profile.name}"}`)}">
                            <code>/give @p minecraft:player_head{SkullOwner:"${escapeHtml(profile.name)}"}</code><i class="bi bi-clipboard"></i>
                        </div>
                        <p class="mcu-muted">Oben ab 1.20.5, unten für 1.13 – 1.20.4.</p>
                    </div>
                </div>`;
            viewer = mcuCreateSkinViewer(result.querySelector('#mcu-ss-canvas'), 240, 320);
            viewer?.loadSkin(profile.skin, { model: profile.slim ? 'slim' : 'default' });
            result.querySelector('#mcu-ss-apply').addEventListener('click', () => mcuApplySkin(profile.skin, profile.slim, profile.name, profile.uuid));
            result.querySelector('#mcu-ss-save').addEventListener('click', () => mcuSave(`${profile.name}.png`, { dataUrl: profile.skin }));
            result.querySelector('#mcu-ss-edit').addEventListener('click', () => {
                if (typeof openSkinEditor === 'function') openSkinEditor({ dataUrl: profile.skin, slim: profile.slim, name: profile.name });
            });
        });
        return () => { stopSearch(); disposeViewer(); };
    }
});

/** Vorderseite eines Capes (10×16 Pixel bei 64×32-Texturen) groß zeichnen. */
function mcuDrawCapeFront(canvas, img) {
    const unit = img.width / 64;
    const ctx = canvas.getContext('2d');
    ctx.imageSmoothingEnabled = false;
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    ctx.drawImage(img, 1 * unit, 1 * unit, 10 * unit, 16 * unit, 0, 0, canvas.width, canvas.height);
}

mcuRegister({
    id: 'cape-stealer',
    category: 'player',
    icon: 'bi-flag',
    name: 'Cape-Stealer',
    desc: 'Minecraft- und OptiFine-Capes eines Spielers ansehen und als PNG speichern.',
    keywords: 'cape umhang optifine download steal',
    render(body, state) {
        body.innerHTML = mcuPlayerSearchHtml('mcu-cs', 'Spielername oder UUID');
        let viewer = null;
        const disposeViewer = () => { viewer?.dispose(); viewer = null; };
        const stopSearch = mcuBindPlayerSearch(body, 'mcu-cs', state, (result, profile) => {
            disposeViewer();
            const capes = [];
            if (profile.cape) capes.push({ id: 'mojang', label: 'Minecraft-Cape', data: profile.cape });
            if (profile.optifine_cape) capes.push({ id: 'optifine', label: 'OptiFine-Cape', data: profile.optifine_cape });
            if (!capes.length) {
                result.innerHTML = `<div class="mcu-card mcu-server-offline"><i class="bi bi-flag"></i><div><strong>${escapeHtml(profile.name)} hat kein Cape</strong><p class="mcu-muted">Weder ein offizielles Minecraft-Cape noch ein OptiFine-Cape gefunden.</p></div></div>`;
                return;
            }
            result.innerHTML = `
                <div class="mcu-player-layout">
                    <div class="mcu-card mcu-viewer-card"><canvas id="mcu-cs-canvas"></canvas></div>
                    <div class="mcu-card">
                        <h3>${escapeHtml(profile.name)}</h3>
                        <div class="mcu-cape-grid">
                            ${capes.map(cape => `
                                <div class="mcu-cape" data-cape="${cape.id}">
                                    <canvas width="100" height="160"></canvas>
                                    <strong>${cape.label}</strong>
                                    <div class="mcu-row">
                                        <button type="button" class="mcu-btn mcu-btn-small" data-show="${cape.id}"><i class="bi bi-eye"></i> Anzeigen</button>
                                        <button type="button" class="mcu-btn mcu-btn-small" data-save-cape="${cape.id}"><i class="bi bi-download"></i> PNG</button>
                                    </div>
                                </div>`).join('')}
                        </div>
                    </div>
                </div>`;
            for (const cape of capes) {
                mcuLoadImage(cape.data).then(img => mcuDrawCapeFront(result.querySelector(`[data-cape="${cape.id}"] canvas`), img)).catch(() => {});
            }
            viewer = mcuCreateSkinViewer(result.querySelector('#mcu-cs-canvas'), 240, 320);
            if (viewer) {
                if (profile.skin) viewer.loadSkin(profile.skin, { model: profile.slim ? 'slim' : 'default' });
                viewer.loadCape(capes[0].data);
                // Von hinten zeigen, damit das Cape sichtbar ist
                viewer.playerObject.rotation.y = Math.PI;
            }
            result.querySelectorAll('[data-show]').forEach(btn => btn.addEventListener('click', () => {
                viewer?.loadCape(capes.find(c => c.id === btn.dataset.show).data);
            }));
            result.querySelectorAll('[data-save-cape]').forEach(btn => btn.addEventListener('click', () => {
                const cape = capes.find(c => c.id === btn.dataset.saveCape);
                mcuSave(`${profile.name}-${cape.id}-cape.png`, { dataUrl: cape.data });
            }));
        });
        return () => { stopSearch(); disposeViewer(); };
    }
});

// ════════════════════════════════════════════════════════════════════════════
// Text & Farben
// ════════════════════════════════════════════════════════════════════════════

mcuRegister({
    id: 'color-codes',
    category: 'text',
    icon: 'bi-palette2',
    name: 'Farbcodes',
    desc: 'Alle Minecraft-Farb- und Formatierungscodes mit Vorschau – Klick kopiert den Code.',
    keywords: 'farben colors codes formatierung paragraph § & chat',
    render(body) {
        body.innerHTML = `
            <div class="mcu-card">
                <div class="mcu-row">
                    <span class="mcu-muted mcu-grow">Klick auf einen Code kopiert ihn. <code>§</code> funktioniert im Spiel (Schilder, server.properties), <code>&amp;</code> in den meisten Plugins.</span>
                    <button type="button" class="mcu-btn mcu-btn-small" data-copy-text="§">§ kopieren</button>
                </div>
                <table class="mcu-table">
                    <thead><tr><th></th><th>Farbe</th><th>Code</th><th>Plugins</th><th>JSON</th><th>Hex</th><th>Vorschau</th></tr></thead>
                    <tbody>
                        ${MCU_COLORS.map(c => `
                            <tr>
                                <td><span class="mcu-swatch" style="background:${c.hex}"></span></td>
                                <td>${escapeHtml(c.label)}</td>
                                <td><button type="button" class="mcu-code-chip" data-copy-text="§${c.code}">§${c.code}</button></td>
                                <td><button type="button" class="mcu-code-chip" data-copy-text="&${c.code}">&amp;${c.code}</button></td>
                                <td><button type="button" class="mcu-code-chip" data-copy-text="${c.id}">${c.id}</button></td>
                                <td><button type="button" class="mcu-code-chip" data-copy-text="${c.hex}">${c.hex}</button></td>
                                <td class="mcu-mc-text mcu-preview-cell">${mcuSegmentsHtml([{ ...mcuEmptyStyle(), color: c.hex, text: 'Minecraft' }])}</td>
                            </tr>`).join('')}
                    </tbody>
                </table>
            </div>
            <div class="mcu-card">
                <h4>Formatierung</h4>
                <table class="mcu-table">
                    <thead><tr><th>Format</th><th>Code</th><th>Plugins</th><th>JSON / MiniMessage</th><th>Vorschau</th></tr></thead>
                    <tbody>
                        ${MCU_FORMATS.map(f => `
                            <tr>
                                <td>${escapeHtml(f.label)}</td>
                                <td><button type="button" class="mcu-code-chip" data-copy-text="§${f.code}">§${f.code}</button></td>
                                <td><button type="button" class="mcu-code-chip" data-copy-text="&${f.code}">&amp;${f.code}</button></td>
                                <td><code>${f.id}</code> · <code>&lt;${f.mini}&gt;</code></td>
                                <td class="mcu-mc-text mcu-preview-cell">${mcuSegmentsHtml([{ ...mcuEmptyStyle(), [f.id]: true, text: 'Minecraft' }])}</td>
                            </tr>`).join('')}
                        <tr>
                            <td>Zurücksetzen</td>
                            <td><button type="button" class="mcu-code-chip" data-copy-text="§r">§r</button></td>
                            <td><button type="button" class="mcu-code-chip" data-copy-text="&r">&amp;r</button></td>
                            <td><code>&lt;reset&gt;</code></td>
                            <td class="mcu-muted">Setzt Farbe und Format zurück</td>
                        </tr>
                    </tbody>
                </table>
            </div>
            <div class="mcu-card">
                <h4>Hex-Farben (ab 1.16)</h4>
                <ul class="mcu-list">
                    <li><code>&amp;#FF8800</code> – Essentials und viele andere Plugins</li>
                    <li><code>&amp;x&amp;F&amp;F&amp;8&amp;8&amp;0&amp;0</code> – Spigot/Bungee-Format</li>
                    <li><code>§x§F§F§8§8§0§0</code> – MOTD in server.properties</li>
                    <li><code>{"text":"Hi","color":"#FF8800"}</code> – JSON (/tellraw, Bücher, Schilder)</li>
                    <li><code>&lt;#FF8800&gt;</code> – MiniMessage (Paper, Velocity)</li>
                </ul>
            </div>`;
        return mcuAnimateObfuscated(body);
    }
});

const MCU_TEXT_FORMATS = [
    { id: 'ampersand', label: '& Codes', convert: (segs) => mcuToLegacy(segs, '&', 'ampersand') },
    { id: 'section', label: '§ Codes', convert: (segs) => mcuToLegacy(segs, '§', 'bungee') },
    { id: 'motd', label: 'MOTD (server.properties)', convert: (segs) => 'motd=' + mcuToMotd(segs) },
    { id: 'tellraw', label: '/tellraw', convert: (segs) => `/tellraw @a ${mcuToJson(segs)}` },
    { id: 'json', label: 'JSON', convert: (segs) => mcuToJson(segs) },
    { id: 'minimessage', label: 'MiniMessage', convert: (segs) => mcuToMiniMessage(segs) }
];

function mcuFormatTabs(id, active) {
    return `<div class="mcu-tabs" id="${id}">${MCU_TEXT_FORMATS.map(f => `<button type="button" data-format="${f.id}" class="${f.id === active ? 'active' : ''}">${escapeHtml(f.label)}</button>`).join('')}</div>`;
}

mcuRegister({
    id: 'color-text',
    category: 'text',
    icon: 'bi-fonts',
    name: 'Farbtext-Generator',
    desc: 'Farbigen Text für Chat, MOTD, Schilder und Plugins schreiben – mit Live-Vorschau.',
    keywords: 'motd farbtext text generator chat tellraw json minimessage farbig',
    render(body, state) {
        state.text = state.text ?? '&6&lLion&e&lCraft &8» &7Willkommen auf dem Server!\n&aJetzt mit &b&nneuen&r &aMinispielen';
        state.format = state.format || 'ampersand';
        body.innerHTML = `
            <div class="mcu-card">
                <div class="mcu-color-toolbar">
                    ${MCU_COLORS.map(c => `<button type="button" class="mcu-color-btn" style="background:${c.hex}" data-insert="&${c.code}" title="${escapeAttr(c.label)} (&${c.code})"></button>`).join('')}
                    <span class="mcu-toolbar-sep"></span>
                    <button type="button" class="mcu-format-btn" data-insert="&l" title="Fett"><b>B</b></button>
                    <button type="button" class="mcu-format-btn" data-insert="&o" title="Kursiv"><i>I</i></button>
                    <button type="button" class="mcu-format-btn" data-insert="&n" title="Unterstrichen"><u>U</u></button>
                    <button type="button" class="mcu-format-btn" data-insert="&m" title="Durchgestrichen"><s>S</s></button>
                    <button type="button" class="mcu-format-btn" data-insert="&k" title="Verschleiert">?!</button>
                    <button type="button" class="mcu-format-btn" data-insert="&r" title="Zurücksetzen"><i class="bi bi-eraser"></i></button>
                    <input type="color" class="mcu-color-input" id="mcu-ct-hex" value="#ff8800" title="Eigene Hex-Farbe einfügen">
                </div>
                <textarea id="mcu-ct-input" class="mcu-input mcu-textarea" rows="4" spellcheck="false"></textarea>
                <div class="mcu-mc-preview mcu-mc-text" id="mcu-ct-preview"></div>
            </div>
            <div class="mcu-card">
                ${mcuFormatTabs('mcu-ct-tabs', state.format)}
                ${mcuOutput('mcu-ct-output', 'Ausgabe')}
                <p class="mcu-muted" id="mcu-ct-length"></p>
            </div>`;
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
            body.querySelector('#mcu-ct-length').textContent = `${converted.length} Zeichen`;
            body.querySelectorAll('#mcu-ct-tabs button').forEach(b => b.classList.toggle('active', b.dataset.format === state.format));
        };
        const insert = (code) => {
            const start = input.selectionStart;
            const end = input.selectionEnd;
            input.setRangeText(code, start, end, 'end');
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
});

const MCU_GRADIENT_PRESETS = [
    { label: 'Gold', colors: ['#FFD700', '#FF8C00'] },
    { label: 'Sonnenuntergang', colors: ['#FF512F', '#F09819', '#FFD200'] },
    { label: 'Ozean', colors: ['#00C6FF', '#0072FF'] },
    { label: 'Lila', colors: ['#DA22FF', '#9733EE'] },
    { label: 'Smaragd', colors: ['#11998E', '#38EF7D'] },
    { label: 'Feuer', colors: ['#F00000', '#FF8000', '#FFF000'] },
    { label: 'Regenbogen', colors: ['#FF0000', '#FF8000', '#FFFF00', '#00FF00', '#00FFFF', '#0000FF', '#8000FF'] }
];

const MCU_GRADIENT_FORMATS = [
    { id: 'ampersand', label: '&#RRGGBB (Essentials & Co.)' },
    { id: 'bungee', label: '&x&R&R&G&G&B&B (Spigot)' },
    { id: 'section', label: '§x§R§R… (Vanilla)' },
    { id: 'motd', label: 'MOTD (server.properties)' },
    { id: 'minimessage', label: 'MiniMessage <gradient>' },
    { id: 'minimessage-chars', label: 'MiniMessage pro Zeichen' },
    { id: 'tellraw', label: '/tellraw (JSON)' }
];

/** Farbe an Position t (0..1) eines Verlaufs mit mehreren Stopps. */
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
        const color = mcuGradientColor(stops, visible > 1 ? index / (visible - 1) : 0);
        segments.push({ ...mcuEmptyStyle(), ...formats, color, text: ch });
        if (ch.trim()) index++;
    }
    return segments;
}

mcuRegister({
    id: 'gradient',
    category: 'text',
    icon: 'bi-rainbow',
    name: 'Verlaufs-Generator',
    desc: 'Text mit Farbverlauf (Hex-Farben) für Chat, MOTD, Plugins und MiniMessage erzeugen.',
    keywords: 'gradient verlauf hex rgb regenbogen rainbow minimessage',
    render(body, state) {
        state.text = state.text ?? 'LionCraft Network';
        state.stops = state.stops || ['#FFD700', '#FF8C00'];
        state.format = state.format || 'ampersand';
        state.formats = state.formats || { bold: true, italic: false, underlined: false, strikethrough: false };
        body.innerHTML = `
            <div class="mcu-card">
                <input type="text" id="mcu-gr-text" class="mcu-input" placeholder="Text eingeben" spellcheck="false">
                <div class="mcu-row mcu-wrap">
                    <div class="mcu-gradient-stops" id="mcu-gr-stops"></div>
                    <button type="button" class="mcu-btn mcu-btn-small" id="mcu-gr-add"><i class="bi bi-plus"></i> Farbe</button>
                    <button type="button" class="mcu-btn mcu-btn-small" id="mcu-gr-reverse" title="Umdrehen"><i class="bi bi-arrow-left-right"></i></button>
                </div>
                <div class="mcu-chips" id="mcu-gr-presets">
                    ${MCU_GRADIENT_PRESETS.map((p, i) => `<button type="button" class="mcu-chip mcu-gradient-chip" data-preset="${i}" style="background:linear-gradient(90deg, ${p.colors.join(', ')})">${escapeHtml(p.label)}</button>`).join('')}
                </div>
                <div class="mcu-checks mcu-checks-inline">
                    <label><input type="checkbox" data-format-toggle="bold"> Fett</label>
                    <label><input type="checkbox" data-format-toggle="italic"> Kursiv</label>
                    <label><input type="checkbox" data-format-toggle="underlined"> Unterstrichen</label>
                    <label><input type="checkbox" data-format-toggle="strikethrough"> Durchgestrichen</label>
                </div>
                <div class="mcu-mc-preview mcu-mc-text mcu-mc-preview-big" id="mcu-gr-preview"></div>
            </div>
            <div class="mcu-card">
                <div class="mcu-row">
                    <label class="mcu-label" for="mcu-gr-format">Format</label>
                    <select id="mcu-gr-format" class="mcu-input mcu-grow">
                        ${MCU_GRADIENT_FORMATS.map(f => `<option value="${f.id}">${escapeHtml(f.label)}</option>`).join('')}
                    </select>
                </div>
                ${mcuOutput('mcu-gr-output', 'Ausgabe')}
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
                    ${state.stops.length > 2 ? `<button type="button" data-remove="${i}" title="Entfernen"><i class="bi bi-x"></i></button>` : ''}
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
                    const close = formatTags.reverse().map(f => `</${f.mini}>`).join('');
                    const colors = state.stops.map(c => c.toLowerCase()).join(':');
                    const text = state.text.replace(/\\/g, '\\\\').replace(/</g, '\\<');
                    output = `${open}<gradient:${colors}>${text}</gradient>${close}`;
                    break;
                }
                case 'minimessage-chars': output = mcuToMiniMessage(segments); break;
                default: output = `/tellraw @a ${mcuToJson(segments)}`;
            }
            body.querySelector('#mcu-gr-output').textContent = output;
            const warn = output.length > 256 ? ' – länger als 256 Zeichen, zu lang für den Chat!' : '';
            body.querySelector('#mcu-gr-length').textContent = `${output.length} Zeichen${warn}`;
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
            state.stops = [...MCU_GRADIENT_PRESETS[Number(btn.dataset.preset)].colors];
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
});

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

mcuRegister({
    id: 'small-text',
    category: 'text',
    icon: 'bi-type',
    name: 'Kleinschrift-Konverter',
    desc: 'Text in ᴋʟᴇɪɴᴇ ʙᴜᴄʜꜱᴛᴀʙᴇɴ, ʰᵒᶜʰᵍᵉˢᵗᵉˡˡᵗ, Ｖｏｌｌｂｒｅｉｔｅ oder umgedreht umwandeln.',
    keywords: 'small caps kleine schrift unicode font text converter',
    render(body, state) {
        state.text = state.text ?? 'Willkommen auf LionCraft';
        state.keepUpper = state.keepUpper ?? false;
        const styles = [
            { id: 'smallcaps', label: 'Kapitälchen (Small Caps)', convert: (t) => mcuMapChars(t, MCU_SMALL_CAPS, { keepUpper: state.keepUpper }) },
            { id: 'superscript', label: 'Hochgestellt', convert: (t) => mcuMapChars(t, MCU_SUPERSCRIPT, { keepUpper: state.keepUpper }) },
            { id: 'fullwidth', label: 'Vollbreite', convert: mcuFullWidth },
            { id: 'upsidedown', label: 'Umgedreht', convert: (t) => [...mcuMapChars(t, MCU_UPSIDE_DOWN)].reverse().join('') }
        ];
        body.innerHTML = `
            <div class="mcu-card">
                <textarea id="mcu-st-input" class="mcu-input mcu-textarea" rows="2" spellcheck="false"></textarea>
                <label class="mcu-check"><input type="checkbox" id="mcu-st-upper"> Großbuchstaben beibehalten</label>
            </div>
            ${styles.map(s => mcuOutput(`mcu-st-${s.id}`, s.label)).join('')}
            <p class="mcu-muted">Funktioniert in Chat, Schildern, Item-Namen und Scoreboards – Minecraft bringt die Zeichen mit.</p>`;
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
});

const MCU_SYMBOLS = [
    { label: 'Pfeile', chars: '← ↑ → ↓ ↔ ↕ ↖ ↗ ↘ ↙ ⇐ ⇑ ⇒ ⇓ ⇔ ➜ ➔ ➤ ➥ ➦ ➨ ➩ ➪ ➭ ➯ ➱ ➲ ⟵ ⟶ ⟷ ↩ ↪ ↺ ↻ ⤴ ⤵ ▲ ▼ ◀ ▶ ▸ ◂ ▴ ▾ » « › ‹' },
    { label: 'Sterne & Funken', chars: '★ ☆ ✦ ✧ ✩ ✪ ✫ ✬ ✭ ✮ ✯ ✰ ✱ ✲ ✳ ✴ ✵ ✶ ✷ ✸ ✹ ✺ ✻ ✼ ✽ ✾ ✿ ❀ ❁ ❂ ❃ ❄ ❅ ❆ ❇ ❈ ❉ ❊ ❋ ⁂ ※ ⚝' },
    { label: 'Herzen & Karten', chars: '❤ ♥ ♡ ❥ ❣ ❦ ❧ ♠ ♤ ♣ ♧ ♦ ♢ ☙' },
    { label: 'Kampf & Werkzeug', chars: '⚔ 🗡 🏹 🛡 ⛏ 🪓 🔱 ⚒ ⚓ ⚖ ⚗ ⚙ ⛓ ☠ ☢ ☣ ⚠ ⚡ 🔥 💣' },
    { label: 'Häkchen & Zeichen', chars: '✔ ✓ ✗ ✘ ✕ ✖ ☐ ☑ ☒ ✚ ✛ ✜ ✝ ✞ ✟ ✠ ☩ ☨ ⊕ ⊗ ⊘ ⊙ ⊚ ⊛ ● ○ ◉ ◎ ◌ ◍ ◆ ◇ ◈ ■ □ ▪ ▫ ▬ ▭' },
    { label: 'Blöcke & Balken', chars: '█ ▓ ▒ ░ ▀ ▄ ▌ ▐ ▖ ▗ ▘ ▙ ▚ ▛ ▜ ▝ ▞ ▟ ▁ ▂ ▃ ▅ ▆ ▇ ▉ ▊ ▋ ▍ ▎ ▏ ━ ┃ ┏ ┓ ┗ ┛ ┣ ┫ ┳ ┻ ╋ ═ ║ ╔ ╗ ╚ ╝ ╠ ╣ ╦ ╩ ╬' },
    { label: 'Wetter & Natur', chars: '☀ ☁ ☂ ☃ ☄ ★ ☾ ☽ ❄ ☔ ⛅ ⛈ ☘ ⚘ ✿ ❀ ♨ ⛰ 🌊 🌙' },
    { label: 'Musik', chars: '♩ ♪ ♫ ♬ ♭ ♮ ♯ 🎵 🎶' },
    { label: 'Schach & Spiele', chars: '♔ ♕ ♖ ♗ ♘ ♙ ♚ ♛ ♜ ♝ ♞ ♟ ⚀ ⚁ ⚂ ⚃ ⚄ ⚅ 🎲' },
    { label: 'Zahlen', chars: '① ② ③ ④ ⑤ ⑥ ⑦ ⑧ ⑨ ⑩ ⑪ ⑫ ⑬ ⑭ ⑮ ⑯ ⑰ ⑱ ⑲ ⑳ ❶ ❷ ❸ ❹ ❺ ❻ ❼ ❽ ❾ ❿ Ⅰ Ⅱ Ⅲ Ⅳ Ⅴ Ⅵ Ⅶ Ⅷ Ⅸ Ⅹ' },
    { label: 'Währung & Mathe', chars: '€ $ £ ¥ ¢ ₿ ₽ ₹ ¤ ± × ÷ ≈ ≠ ≤ ≥ ∞ √ ∑ ∏ π µ ° ‰ ½ ⅓ ¼ ¾ ²  ³' },
    { label: 'Sonstiges', chars: '☺ ☻ ☹ ♀ ♂ ⚥ ☮ ☯ ☪ ☸ ✌ ☝ ✍ ✉ ✎ ✏ ✐ ⌚ ⌛ ⏳ ☎ ☏ ⌂ ⚑ ⚐ ♻ © ® ™ § ¶ † ‡ • ¦ ¨ ‼ ⁉' }
];

mcuRegister({
    id: 'symbols',
    category: 'text',
    icon: 'bi-emoji-smile',
    name: 'Unicode-Symbole',
    desc: 'Sonderzeichen für Chat, Schilder, Scoreboards und Item-Namen – Klick kopiert.',
    keywords: 'symbole unicode zeichen emoji herz stern pfeil sonderzeichen',
    render(body) {
        body.innerHTML = `
            <p class="mcu-muted">Klick auf ein Symbol kopiert es. Farbige Emojis zeigt Minecraft einfarbig an.</p>
            ${MCU_SYMBOLS.map(group => `
                <div class="mcu-card">
                    <h4>${escapeHtml(group.label)}</h4>
                    <div class="mcu-symbol-grid">
                        ${group.chars.split(/\s+/).filter(Boolean).map(ch => {
                            const code = 'U+' + ch.codePointAt(0).toString(16).toUpperCase().padStart(4, '0');
                            return `<button type="button" class="mcu-symbol" data-copy-text="${escapeAttr(ch)}" title="${code}">${escapeHtml(ch)}</button>`;
                        }).join('')}
                    </div>
                </div>`).join('')}`;
    }
});

// ════════════════════════════════════════════════════════════════════════════
// Spiel & Welt
// ════════════════════════════════════════════════════════════════════════════

// ── Texturen aus dem Client-JAR (gemeinsam mit dem Icon-Editor-Backend) ─────

const mcuTextureCache = new Map();
const mcuTexturePromises = new Map();

/** Lädt Texturen (z. B. `block/stone`) als Bilder; fehlende werden als null gemerkt. */
async function mcuEnsureTextures(paths) {
    const unique = [...new Set(paths.filter(Boolean))];
    const missing = unique.filter(p => !mcuTextureCache.has(p) && !mcuTexturePromises.has(p));
    for (let i = 0; i < missing.length; i += 300) {
        const chunk = missing.slice(i, i + 300);
        const promise = invoke('get_icon_textures', { paths: chunk })
            .then(urls => Promise.all(chunk.map(async path => {
                const url = urls?.[path];
                try {
                    mcuTextureCache.set(path, url ? await mcuLoadImage(url) : null);
                } catch (_e) {
                    mcuTextureCache.set(path, null);
                }
            })))
            .catch(() => chunk.forEach(path => mcuTextureCache.set(path, null)))
            .finally(() => chunk.forEach(path => mcuTexturePromises.delete(path)));
        chunk.forEach(path => mcuTexturePromises.set(path, promise));
    }
    await Promise.all(unique.map(p => mcuTexturePromises.get(p)).filter(Boolean));
}

// Graue Texturen, die im Spiel je nach Biom/Farbe eingefärbt werden
const MCU_TINTS = {
    'block/grass_block_top': '#91BD59', 'block/short_grass': '#91BD59', 'block/fern': '#91BD59',
    'block/tall_grass_top': '#91BD59', 'block/large_fern_top': '#91BD59', 'block/vine': '#59AE30',
    'block/oak_leaves': '#59AE30', 'block/jungle_leaves': '#59AE30', 'block/acacia_leaves': '#59AE30',
    'block/dark_oak_leaves': '#59AE30', 'block/mangrove_leaves': '#8DB127', 'block/birch_leaves': '#80A755',
    'block/spruce_leaves': '#619961', 'block/lily_pad': '#208030',
    'item/potion_overlay': '#385DC6', 'item/tipped_arrow_head': '#385DC6',
    'item/leather_helmet': '#A06540', 'item/leather_chestplate': '#A06540', 'item/leather_leggings': '#A06540',
    'item/leather_boots': '#A06540', 'item/leather_horse_armor': '#A06540'
};

function mcuItemTexturePaths(item) {
    const icon = item.icon || {};
    if (icon.kind === 'flat') return [icon.texture, icon.overlay].filter(Boolean);
    if (icon.kind === 'cube') return [icon.top, icon.left, icon.right];
    // Per Code gezeichnete Items (Shulker-Kisten, Banner …): Blocktextur als Ersatz
    return [`block/${item.id}`];
}

/** Zeichnet ein Item-Icon (flach oder isometrischer Block). Gibt false zurück, wenn Texturen fehlen. */
function mcuDrawItem(canvas, item) {
    const ctx = canvas.getContext('2d');
    const size = canvas.width;
    ctx.clearRect(0, 0, size, size);
    ctx.imageSmoothingEnabled = false;
    const icon = item.icon || {};
    const tex = (path) => mcuTextureCache.get(path) || null;
    if (icon.kind === 'flat') {
        const base = tex(icon.texture);
        if (!base) return false;
        const pad = Math.round(size * 0.08);
        for (const path of [icon.texture, icon.overlay]) {
            const img = tex(path);
            if (img) ctx.drawImage(iconFaceTile(img, iconFrameRect(img), MCU_TINTS[path] || null, 0), pad, pad, size - pad * 2, size - pad * 2);
        }
        return true;
    }
    const cube = icon.kind === 'cube'
        ? { top: icon.top, left: icon.left, right: icon.right, height: icon.height || 1 }
        : { top: `block/${item.id}`, left: `block/${item.id}`, right: `block/${item.id}`, height: 1 };
    const top = tex(cube.top);
    const left = tex(cube.left);
    const right = tex(cube.right);
    if (!top || !left || !right) return false;
    const faces = {
        top: iconFaceTile(top, iconFrameRect(top), MCU_TINTS[cube.top] || null, 0),
        left: iconFaceTile(left, iconFrameRect(left, cube.height), MCU_TINTS[cube.left] || null, 0.16),
        right: iconFaceTile(right, iconFrameRect(right, cube.height), MCU_TINTS[cube.right] || null, 0.32)
    };
    drawIsoCube(ctx, size, faces, { edge: size * 0.48, height: cube.height });
    return true;
}

let mcuItemCatalog = null;

mcuRegister({
    id: 'item-ids',
    category: 'world',
    icon: 'bi-grid-3x3',
    name: 'Item-IDs',
    desc: 'Alle Items und Blöcke deiner neuesten Minecraft-Version mit ID, Namen und /give-Befehl.',
    keywords: 'items ids blöcke blocks give namespace liste id',
    render(body, state) {
        state.query = state.query || '';
        body.innerHTML = `
            <div class="mcu-card mcu-sticky">
                <div class="mcu-row">
                    <input type="search" class="mcu-input mcu-grow" id="mcu-items-search" placeholder="Item suchen (Name oder ID)" spellcheck="false">
                    <span class="mcu-muted" id="mcu-items-count"></span>
                </div>
                <div id="mcu-items-detail" class="mcu-item-detail mcu-muted">Klick auf ein Item zeigt ID und Befehle.</div>
            </div>
            <div id="mcu-items-grid" class="mcu-item-grid">${mcuSpinner('Lese Items aus dem Spiel...')}</div>`;
        const search = body.querySelector('#mcu-items-search');
        const grid = body.querySelector('#mcu-items-grid');
        const detail = body.querySelector('#mcu-items-detail');
        const count = body.querySelector('#mcu-items-count');
        search.value = state.query;
        let observer = null;
        let cancelled = false;
        const pending = new Set();
        let flushScheduled = false;

        const flush = async () => {
            flushScheduled = false;
            const batch = [...pending];
            pending.clear();
            await mcuEnsureTextures(batch.flatMap(({ item }) => mcuItemTexturePaths(item)));
            if (cancelled) return;
            for (const { item, canvas } of batch) {
                if (!mcuDrawItem(canvas, item)) canvas.closest('.mcu-item')?.classList.add('no-icon');
            }
        };

        const showDetail = (item) => {
            detail.classList.remove('mcu-muted');
            const giveNew = `/give @p minecraft:${item.id}`;
            detail.innerHTML = `
                <canvas width="64" height="64" class="mcu-item-detail-icon"></canvas>
                <div class="mcu-grow">
                    <strong>${escapeHtml(item.name)}</strong>
                    ${item.english !== item.name ? `<small class="mcu-muted"> · ${escapeHtml(item.english)}</small>` : ''}
                    <div class="mcu-chips">
                        <button type="button" class="mcu-code-chip" data-copy-text="minecraft:${item.id}">minecraft:${item.id}</button>
                        <button type="button" class="mcu-code-chip" data-copy-text="${item.id}">${item.id}</button>
                        <button type="button" class="mcu-code-chip" data-copy-text="${giveNew}">${giveNew}</button>
                        <button type="button" class="mcu-code-chip" data-copy-text="${giveNew} 64">${giveNew} 64</button>
                    </div>
                </div>`;
            mcuEnsureTextures(mcuItemTexturePaths(item)).then(() => {
                const canvas = detail.querySelector('canvas');
                if (canvas && !cancelled) mcuDrawItem(canvas, item);
            });
        };

        const applyFilter = () => {
            const q = state.query.trim().toLowerCase().replace(/^minecraft:/, '');
            let visible = 0;
            grid.querySelectorAll('.mcu-item').forEach(el => {
                const match = !q || el.dataset.search.includes(q);
                el.hidden = !match;
                if (match) visible++;
            });
            count.textContent = `${visible} von ${mcuItemCatalog?.length || 0}`;
        };

        const renderGrid = (items) => {
            grid.innerHTML = items.map((item, i) => `
                <button type="button" class="mcu-item" data-index="${i}" data-search="${escapeAttr(`${item.id} ${item.name} ${item.english}`.toLowerCase())}" title="minecraft:${item.id}">
                    <canvas width="64" height="64"></canvas>
                    <span>${escapeHtml(item.name)}</span>
                    <small>${item.id}</small>
                </button>`).join('');
            observer = new IntersectionObserver(entries => {
                for (const entry of entries) {
                    if (!entry.isIntersecting) continue;
                    observer.unobserve(entry.target);
                    const item = items[Number(entry.target.dataset.index)];
                    pending.add({ item, canvas: entry.target.querySelector('canvas') });
                }
                if (pending.size && !flushScheduled) {
                    flushScheduled = true;
                    setTimeout(flush, 30);
                }
            }, { root: document.getElementById('mcu-panel'), rootMargin: '300px' });
            grid.querySelectorAll('.mcu-item').forEach(el => observer.observe(el));
            grid.addEventListener('click', (e) => {
                const el = e.target.closest('.mcu-item');
                if (!el) return;
                grid.querySelectorAll('.mcu-item.active').forEach(a => a.classList.remove('active'));
                el.classList.add('active');
                showDetail(items[Number(el.dataset.index)]);
            });
            applyFilter();
        };

        search.addEventListener('input', () => { state.query = search.value; applyFilter(); });
        (async () => {
            try {
                if (!mcuItemCatalog) mcuItemCatalog = await invoke('mcutils_item_catalog', { language: mcuGameLanguage() });
                if (!cancelled) renderGrid(mcuItemCatalog);
            } catch (error) {
                if (!cancelled) grid.innerHTML = `<div class="mcu-error">Items konnten nicht gelesen werden: ${escapeHtml(String(error))}</div>`;
            }
        })();
        return () => { cancelled = true; observer?.disconnect(); };
    }
});

// ── Inventar-Slots ──────────────────────────────────────────────────────────

const MCU_INVENTORIES = [
    {
        id: 'player', label: 'Spieler',
        sections: [
            { label: 'Rüstung', cols: 1, slots: [[103, 'armor.head'], [102, 'armor.chest'], [101, 'armor.legs'], [100, 'armor.feet']] },
            { label: 'Zweithand', cols: 1, slots: [[-106, 'weapon.offhand']] },
            { label: 'Inventar', cols: 9, slots: Array.from({ length: 27 }, (_, i) => [9 + i, `inventory.${i}`]) },
            { label: 'Schnellleiste', cols: 9, slots: Array.from({ length: 9 }, (_, i) => [i, `hotbar.${i}`]) }
        ]
    },
    { id: 'chest', label: 'Truhe / Fass / Shulker', sections: [{ cols: 9, slots: Array.from({ length: 27 }, (_, i) => [i, `container.${i}`]) }] },
    { id: 'double', label: 'Doppeltruhe', sections: [{ cols: 9, slots: Array.from({ length: 54 }, (_, i) => [i, `container.${i}`]) }] },
    { id: 'dispenser', label: 'Werfer / Spender / Crafter', sections: [{ cols: 3, slots: Array.from({ length: 9 }, (_, i) => [i, `container.${i}`]) }] },
    { id: 'hopper', label: 'Trichter', sections: [{ cols: 5, slots: Array.from({ length: 5 }, (_, i) => [i, `container.${i}`]) }] },
    {
        id: 'furnace', label: 'Ofen / Räucherofen / Schmelzofen',
        sections: [
            { label: 'Zutat', cols: 1, slots: [[0, 'container.0']] },
            { label: 'Brennstoff', cols: 1, slots: [[1, 'container.1']] },
            { label: 'Ergebnis', cols: 1, slots: [[2, 'container.2']] }
        ]
    },
    {
        id: 'brewing', label: 'Braustand',
        sections: [
            { label: 'Zutat', cols: 1, slots: [[3, 'container.3']] },
            { label: 'Lohenstaub', cols: 1, slots: [[4, 'container.4']] },
            { label: 'Flaschen', cols: 3, slots: [[0, 'container.0'], [1, 'container.1'], [2, 'container.2']] }
        ]
    },
    { id: 'ender', label: 'Endertruhe', sections: [{ cols: 9, slots: Array.from({ length: 27 }, (_, i) => [i, `enderchest.${i}`]) }] }
];

mcuRegister({
    id: 'inventory-slots',
    category: 'world',
    icon: 'bi-grid-3x3-gap',
    name: 'Inventar-Slots',
    desc: 'Slot-Nummern für /item, /data, NBT und Plugins in allen wichtigen Inventaren.',
    keywords: 'slots inventar slot nummer item replace container hotbar armor nbt',
    render(body, state) {
        state.inventory = state.inventory || 'player';
        state.mode = state.mode || 'number';
        body.innerHTML = `
            <div class="mcu-card">
                <div class="mcu-chips" id="mcu-inv-tabs">
                    ${MCU_INVENTORIES.map(inv => `<button type="button" class="mcu-chip" data-inv="${inv.id}">${escapeHtml(inv.label)}</button>`).join('')}
                </div>
                <div class="mcu-segmented" id="mcu-inv-mode">
                    <button type="button" data-value="number">Slot-Nummer (NBT)</button>
                    <button type="button" data-value="name">/item-Slotname</button>
                </div>
            </div>
            <div class="mcu-card mcu-center">
                <div id="mcu-inv-view" class="mcu-inventory"></div>
                <div class="mcu-inv-info" id="mcu-inv-info">Fahre über einen Slot für Details – Klick kopiert.</div>
            </div>
            <div class="mcu-card">
                <ul class="mcu-list">
                    <li><code>/item replace entity @s hotbar.0 with minecraft:diamond_sword</code> – Item in einen Slot legen</li>
                    <li><code>/item replace block ~ ~-1 ~ container.4 with minecraft:apple</code> – Slot in einem Block (Truhe, Ofen …)</li>
                    <li><code>/data get entity @s Inventory[{Slot:0b}]</code> – Slot-Nummern aus der Spalte „NBT“</li>
                    <li>Plugin-Menüs (Bukkit): oberes Inventar zählt ab 0, danach folgt das Spielerinventar.</li>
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
                    ${section.label ? `<div class="mcu-inv-label">${escapeHtml(section.label)}</div>` : ''}
                    <div class="mcu-inv-grid" style="grid-template-columns: repeat(${section.cols}, var(--mcu-slot))">
                        ${section.slots.map(([number, name]) => `
                            <button type="button" class="mcu-slot" data-number="${number}" data-name="${name}">
                                <span>${state.mode === 'number' ? number : name.split('.').pop()}</span>
                            </button>`).join('')}
                    </div>
                </div>`).join('');
            view.querySelectorAll('.mcu-slot').forEach(slot => {
                slot.addEventListener('mouseenter', () => {
                    info.innerHTML = `NBT-Slot <strong>${slot.dataset.number}</strong> · /item-Slot <strong>${slot.dataset.name}</strong>`;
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
});

// ── Sounds ──────────────────────────────────────────────────────────────────

let mcuAudioContext = null;
const mcuSoundBuffers = new Map();
let mcuSoundEvents = null;

function mcuAudio() {
    if (!mcuAudioContext) mcuAudioContext = new (window.AudioContext || window.webkitAudioContext)();
    if (mcuAudioContext.state === 'suspended') mcuAudioContext.resume();
    return mcuAudioContext;
}

/** Sound-Datei (z. B. `note/harp2`) laden und dekodieren; gemerkt für schnelles Abspielen. */
async function mcuSoundBuffer(name) {
    if (mcuSoundBuffers.has(name)) return mcuSoundBuffers.get(name);
    const promise = (async () => {
        const dataUrl = await invoke('mcutils_sound_file', { name });
        const binary = atob(dataUrl.split(',')[1]);
        const bytes = new Uint8Array(binary.length);
        for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
        try {
            return { buffer: await mcuAudio().decodeAudioData(bytes.buffer) };
        } catch (_e) {
            // Web Audio kann OGG hier nicht dekodieren → normales <audio> versuchen
            return { dataUrl };
        }
    })();
    mcuSoundBuffers.set(name, promise);
    if (mcuSoundBuffers.size > 150) mcuSoundBuffers.delete(mcuSoundBuffers.keys().next().value);
    try {
        return await promise;
    } catch (error) {
        mcuSoundBuffers.delete(name);
        throw error;
    }
}

/** Spielt einen Sound mit Lautstärke und Tonhöhe (wie /playsound). Gibt eine Stopp-Funktion zurück. */
async function mcuPlaySound(name, { volume = 1, pitch = 1 } = {}) {
    const sound = await mcuSoundBuffer(name);
    if (sound.buffer) {
        const ctx = mcuAudio();
        const source = ctx.createBufferSource();
        source.buffer = sound.buffer;
        source.playbackRate.value = pitch;
        const gain = ctx.createGain();
        gain.gain.value = volume;
        source.connect(gain).connect(ctx.destination);
        source.start();
        return () => { try { source.stop(); } catch (_e) { /* schon fertig */ } };
    }
    const audio = new Audio(sound.dataUrl);
    audio.volume = mcuClamp(volume, 0, 1);
    audio.preservesPitch = false;
    audio.webkitPreservesPitch = false;
    audio.playbackRate = pitch;
    audio.play();
    return () => audio.pause();
}

async function mcuLoadSoundEvents() {
    if (!mcuSoundEvents) mcuSoundEvents = await invoke('mcutils_sound_events', { language: mcuGameLanguage() });
    return mcuSoundEvents;
}

mcuRegister({
    id: 'sounds',
    category: 'world',
    icon: 'bi-volume-up',
    name: 'Sound-Explorer',
    desc: 'Alle Minecraft-Sounds anhören und den passenden /playsound-Befehl kopieren.',
    keywords: 'sound sounds playsound geräusche musik audio anhören',
    render(body, state) {
        state.query = state.query || '';
        state.category = state.category || '';
        state.volume = state.volume ?? 0.8;
        state.pitch = state.pitch ?? 1;
        body.innerHTML = `
            <div class="mcu-card mcu-sticky">
                <div class="mcu-row">
                    <input type="search" class="mcu-input mcu-grow" id="mcu-snd-search" placeholder="Sound suchen (z. B. creeper, door, levelup)" spellcheck="false">
                    <span class="mcu-muted" id="mcu-snd-count"></span>
                </div>
                <div class="mcu-chips" id="mcu-snd-cats"></div>
                <div class="mcu-row">
                    <label class="mcu-label" for="mcu-snd-volume">Lautstärke</label>
                    <input type="range" id="mcu-snd-volume" min="0" max="1" step="0.05" class="mcu-grow">
                    <label class="mcu-label" for="mcu-snd-pitch">Tonhöhe</label>
                    <input type="range" id="mcu-snd-pitch" min="0.5" max="2" step="0.05" class="mcu-grow">
                    <strong class="mcu-value" id="mcu-snd-pitch-label"></strong>
                </div>
            </div>
            <div id="mcu-snd-list" class="mcu-sound-list">${mcuSpinner('Lese Sounds...')}</div>`;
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
        let stopCurrent = null;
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
                <button type="button" class="mcu-icon-btn" data-command="${index}" title="/playsound kopieren"><i class="bi bi-clipboard"></i></button>
            </div>`;
        const showMore = () => {
            const next = filtered.slice(shown, shown + 80);
            list.querySelector('.mcu-more')?.remove();
            list.insertAdjacentHTML('beforeend', next.map((ev, i) => rowHtml(ev, shown + i)).join(''));
            shown += next.length;
            if (shown < filtered.length) {
                list.insertAdjacentHTML('beforeend', `<button type="button" class="mcu-btn mcu-more">Weitere ${filtered.length - shown} anzeigen</button>`);
            }
        };
        const applyFilter = () => {
            const q = state.query.trim().toLowerCase();
            filtered = events.filter(ev => (!state.category || ev.event.startsWith(state.category + '.'))
                && (!q || ev.event.includes(q) || (ev.subtitle || '').toLowerCase().includes(q)));
            body.querySelector('#mcu-snd-count').textContent = `${filtered.length} Sounds`;
            body.querySelectorAll('[data-cat]').forEach(b => b.classList.toggle('active', b.dataset.cat === state.category));
            list.innerHTML = filtered.length ? '' : '<div class="mcu-empty-small">Keine Sounds gefunden</div>';
            shown = 0;
            showMore();
        };
        list.addEventListener('click', async (e) => {
            if (e.target.closest('.mcu-more')) { showMore(); return; }
            const copy = e.target.closest('[data-command]');
            if (copy) { mcuCopy(command(filtered[Number(copy.dataset.command)].event)); return; }
            const play = e.target.closest('.mcu-play');
            if (!play) return;
            stopCurrent?.();
            play.classList.add('playing');
            try {
                stopCurrent = await mcuPlaySound(play.dataset.file, { volume: state.volume, pitch: state.pitch });
            } catch (error) {
                showToast('Sound konnte nicht abgespielt werden: ' + error, 'error', 4000);
            } finally {
                setTimeout(() => play.classList.remove('playing'), 400);
            }
        });
        search.addEventListener('input', () => { state.query = search.value; applyFilter(); });
        volume.addEventListener('input', () => { state.volume = Number(volume.value); });
        const updatePitch = () => { body.querySelector('#mcu-snd-pitch-label').textContent = state.pitch.toFixed(2); };
        pitch.addEventListener('input', () => { state.pitch = Number(pitch.value); updatePitch(); });
        updatePitch();
        (async () => {
            try {
                events = await mcuLoadSoundEvents();
                if (cancelled) return;
                const categories = [...new Set(events.map(ev => ev.event.split('.')[0]))].sort();
                body.querySelector('#mcu-snd-cats').innerHTML = [`<button type="button" class="mcu-chip" data-cat="">Alle</button>`,
                    ...categories.map(c => `<button type="button" class="mcu-chip" data-cat="${escapeAttr(c)}">${escapeHtml(c)}</button>`)].join('');
                body.querySelectorAll('[data-cat]').forEach(b => b.addEventListener('click', () => { state.category = b.dataset.cat; applyFilter(); }));
                applyFilter();
            } catch (error) {
                if (!cancelled) list.innerHTML = `<div class="mcu-error">${escapeHtml(String(error))}</div>`;
            }
        })();
        return () => { cancelled = true; stopCurrent?.(); };
    }
});

// ── Tageszeit ───────────────────────────────────────────────────────────────

const MCU_DAY_EVENTS = [
    { tick: 0, label: 'Sonnenaufgang vorbei, Tag beginnt' },
    { tick: 1000, label: 'Tag', command: 'day' },
    { tick: 6000, label: 'Mittag', command: 'noon' },
    { tick: 12000, label: 'Sonnenuntergang beginnt' },
    { tick: 12542, label: 'Betten nutzbar (klares Wetter)' },
    { tick: 13000, label: 'Nacht', command: 'night' },
    { tick: 13188, label: 'Feindliche Mobs spawnen' },
    { tick: 18000, label: 'Mitternacht', command: 'midnight' },
    { tick: 22812, label: 'Feindliche Mobs spawnen nicht mehr' },
    { tick: 23000, label: 'Sonnenaufgang beginnt' },
    { tick: 23460, label: 'Betten nicht mehr nutzbar' }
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
    if (tick < 12000) return { label: 'Tag', icon: 'bi-sun' };
    if (tick < 13000) return { label: 'Sonnenuntergang', icon: 'bi-sunset' };
    if (tick < 23000) return { label: 'Nacht', icon: 'bi-moon-stars' };
    return { label: 'Sonnenaufgang', icon: 'bi-sunrise' };
}

function mcuDrawDayDial(canvas, tick) {
    const ctx = canvas.getContext('2d');
    const size = canvas.width;
    const c = size / 2;
    ctx.clearRect(0, 0, size, size);
    // Himmel: Farbe je nach Tageszeit
    const daylight = mcuClamp((Math.cos(((tick - 6000) / 24000) * Math.PI * 2) + 0.25) / 1.25, 0, 1);
    const sky = mcuRgbToHex([20 + 100 * daylight, 24 + 150 * daylight, 48 + 200 * daylight]);
    const gradient = ctx.createRadialGradient(c, c, size * 0.05, c, c, size * 0.48);
    gradient.addColorStop(0, sky);
    gradient.addColorStop(1, mcuRgbToHex([10 + 60 * daylight, 12 + 90 * daylight, 30 + 140 * daylight]));
    ctx.fillStyle = gradient;
    ctx.beginPath();
    ctx.arc(c, c, size * 0.48, 0, Math.PI * 2);
    ctx.fill();
    // Horizont
    ctx.fillStyle = 'rgba(70, 120, 50, 0.85)';
    ctx.beginPath();
    ctx.arc(c, c, size * 0.48, 0, Math.PI);
    ctx.fill();
    // Sonne (Mittag oben) und Mond gegenüber
    const angle = ((tick - 6000) / 24000) * Math.PI * 2 - Math.PI / 2;
    const r = size * 0.36;
    const sunPos = [c + Math.cos(angle) * r, c + Math.sin(angle) * r];
    const moonPos = [c - Math.cos(angle) * r, c - Math.sin(angle) * r];
    ctx.fillStyle = '#FFE15A';
    ctx.fillRect(sunPos[0] - size * 0.06, sunPos[1] - size * 0.06, size * 0.12, size * 0.12);
    ctx.fillStyle = '#E8ECF5';
    ctx.fillRect(moonPos[0] - size * 0.045, moonPos[1] - size * 0.045, size * 0.09, size * 0.09);
    ctx.strokeStyle = 'rgba(255, 255, 255, 0.2)';
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.arc(c, c, size * 0.48, 0, Math.PI * 2);
    ctx.stroke();
}

mcuRegister({
    id: 'daylight',
    category: 'world',
    icon: 'bi-brightness-high',
    name: 'Tageszeit-Rechner',
    desc: 'Ticks in Uhrzeit umrechnen, Tag/Nacht-Phasen sehen und /time-Befehle kopieren.',
    keywords: 'zeit time ticks tag nacht daylight cycle uhrzeit time set',
    render(body, state) {
        state.tick = state.tick ?? 6000;
        body.innerHTML = `
            <div class="mcu-day-layout">
                <div class="mcu-card mcu-center">
                    <canvas id="mcu-day-dial" width="220" height="220"></canvas>
                    <div class="mcu-day-clock"><i class="bi" id="mcu-day-icon"></i> <span id="mcu-day-clock"></span></div>
                    <div class="mcu-muted" id="mcu-day-phase"></div>
                </div>
                <div class="mcu-card">
                    <div class="mcu-form-grid">
                        <label class="mcu-label" for="mcu-day-range">Ticks</label>
                        <div class="mcu-row"><input type="range" id="mcu-day-range" min="0" max="23999" class="mcu-grow"><input type="number" id="mcu-day-ticks" class="mcu-input mcu-input-small" min="0" max="23999"></div>
                        <label class="mcu-label" for="mcu-day-time">Uhrzeit</label>
                        <input type="text" id="mcu-day-time" class="mcu-input mcu-input-small" placeholder="HH:MM">
                    </div>
                    <div class="mcu-kv" id="mcu-day-info"></div>
                    ${mcuOutput('mcu-day-command', 'Befehl')}
                </div>
            </div>
            <div class="mcu-card">
                <h4>Ablauf eines Tages (20 Minuten)</h4>
                <div class="mcu-day-events">
                    ${MCU_DAY_EVENTS.map(ev => `
                        <button type="button" class="mcu-day-event" data-tick="${ev.tick}">
                            <strong>${ev.tick}</strong><span>${mcuTickToClock(ev.tick)}</span><span class="mcu-grow">${escapeHtml(ev.label)}</span>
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
            body.querySelector('#mcu-day-phase').textContent = phase.label;
            const realSeconds = state.tick / 20;
            const untilNight = ((13000 - state.tick + 24000) % 24000) / 20;
            const untilDay = ((24000 - state.tick) % 24000) / 20;
            const fmt = (s) => `${Math.floor(s / 60)} min ${Math.round(s % 60)} s`;
            const hostile = state.tick >= 13188 && state.tick < 22812;
            const bed = state.tick >= 12542 && state.tick < 23460;
            body.querySelector('#mcu-day-info').innerHTML = `
                <div><span>Seit Tagesbeginn</span><strong>${fmt(realSeconds)} Echtzeit</strong></div>
                <div><span>Bis zur Nacht</span><strong>${fmt(untilNight)}</strong></div>
                <div><span>Bis zum nächsten Morgen</span><strong>${fmt(untilDay)}</strong></div>
                <div><span>Feindliche Mobs</span><strong>${hostile ? 'Spawnen' : 'Spawnen nicht (im Hellen)'}</strong></div>
                <div><span>Betten</span><strong>${bed ? 'Nutzbar' : 'Nicht nutzbar'}</strong></div>`;
            body.querySelector('#mcu-day-command').textContent = `/time set ${state.tick}`;
        };
        range.addEventListener('input', () => { state.tick = Number(range.value); update('range'); });
        ticks.addEventListener('input', () => { state.tick = Number(ticks.value) || 0; update('ticks'); });
        time.addEventListener('change', () => {
            const tick = mcuClockToTick(time.value);
            if (tick === null) { showToast('Uhrzeit bitte als HH:MM eingeben', 'warning', 2500); return; }
            state.tick = tick;
            update('time');
        });
        body.querySelectorAll('[data-tick]').forEach(btn => btn.addEventListener('click', () => { state.tick = Number(btn.dataset.tick); update(); }));
        update();
    }
});

// ── Koordinaten ─────────────────────────────────────────────────────────────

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

mcuRegister({
    id: 'coordinates',
    category: 'world',
    icon: 'bi-geo-alt',
    name: 'Koordinaten-Umrechner',
    desc: 'Oberwelt ↔ Nether umrechnen, Chunk und Region-Datei bestimmen, Schleim-Chunks finden.',
    keywords: 'koordinaten nether overworld chunk region mca slime schleim portal',
    render(body, state) {
        Object.assign(state, { x: state.x ?? 0, y: state.y ?? 64, z: state.z ?? 0, dimension: state.dimension || 'overworld', seed: state.seed ?? '' });
        body.innerHTML = `
            <div class="mcu-card">
                <div class="mcu-segmented" id="mcu-co-dim">
                    <button type="button" data-value="overworld"><i class="bi bi-tree"></i> Oberwelt</button>
                    <button type="button" data-value="nether"><i class="bi bi-fire"></i> Nether</button>
                </div>
                <div class="mcu-coords">
                    <label>X <input type="number" id="mcu-co-x" class="mcu-input"></label>
                    <label>Y <input type="number" id="mcu-co-y" class="mcu-input"></label>
                    <label>Z <input type="number" id="mcu-co-z" class="mcu-input"></label>
                </div>
            </div>
            <div class="mcu-card">
                <div class="mcu-kv" id="mcu-co-info"></div>
            </div>
            <div class="mcu-card">
                <h4>Teleport-Befehle</h4>
                <div id="mcu-co-commands"></div>
            </div>
            <div class="mcu-card">
                <h4>Schleim-Chunk (Java Edition)</h4>
                <div class="mcu-row">
                    <input type="text" id="mcu-co-seed" class="mcu-input mcu-grow" placeholder="Welt-Seed (/seed)" spellcheck="false">
                    <span id="mcu-co-slime" class="mcu-badge"></span>
                </div>
                <div class="mcu-slime-map" id="mcu-co-slime-map"></div>
                <p class="mcu-muted">Ausschnitt 15×15 Chunks um deine Position – grün sind Schleim-Chunks, der Rahmen markiert deinen Chunk. Schleime spawnen dort unter Y 40.</p>
            </div>`;
        const dim = body.querySelector('#mcu-co-dim');
        const update = () => {
            dim.querySelectorAll('button').forEach(b => b.classList.toggle('active', b.dataset.value === state.dimension));
            const { x, y, z } = state;
            const nether = state.dimension === 'nether';
            const other = nether ? { x: x * 8, z: z * 8, label: 'In der Oberwelt' } : { x: Math.floor(x / 8), z: Math.floor(z / 8), label: 'Im Nether' };
            const bx = Math.floor(x);
            const bz = Math.floor(z);
            const cx = Math.floor(bx / 16);
            const cz = Math.floor(bz / 16);
            const distance = Math.round(Math.hypot(x, z));
            body.querySelector('#mcu-co-info').innerHTML = `
                <div><span>${other.label}</span><strong data-copy-text="${other.x} ${y} ${other.z}">${other.x} / ${y} / ${other.z}</strong></div>
                <div><span>Chunk</span><strong>${cx}, ${cz}</strong></div>
                <div><span>Position im Chunk</span><strong>${((bx % 16) + 16) % 16}, ${((bz % 16) + 16) % 16}</strong></div>
                <div><span>Chunk-Bereich</span><strong>${cx * 16} … ${cx * 16 + 15}, ${cz * 16} … ${cz * 16 + 15}</strong></div>
                <div><span>Chunk-Abschnitt (Y)</span><strong>${Math.floor(y / 16)}</strong></div>
                <div><span>Region-Datei</span><strong class="mcu-mono">r.${Math.floor(cx / 32)}.${Math.floor(cz / 32)}.mca</strong></div>
                <div><span>Entfernung zum Ursprung</span><strong>${distance.toLocaleString('de-DE')} Blöcke</strong></div>`;
            const here = nether ? 'minecraft:the_nether' : 'minecraft:overworld';
            const there = nether ? 'minecraft:overworld' : 'minecraft:the_nether';
            const commands = [
                `/tp @s ${x} ${y} ${z}`,
                `/execute in ${here} run tp @s ${x} ${y} ${z}`,
                `/execute in ${there} run tp @s ${other.x} ${y} ${other.z}`
            ];
            body.querySelector('#mcu-co-commands').innerHTML = commands.map(cmd => `<div class="mcu-command" data-copy-text="${escapeAttr(cmd)}"><code>${escapeHtml(cmd)}</code><i class="bi bi-clipboard"></i></div>`).join('');

            const seed = mcuParseSeed(state.seed);
            const badge = body.querySelector('#mcu-co-slime');
            const map = body.querySelector('#mcu-co-slime-map');
            if (seed === null || nether) {
                badge.textContent = nether ? 'Nur in der Oberwelt' : 'Seed eingeben';
                badge.className = 'mcu-badge';
                map.innerHTML = '';
                return;
            }
            const slime = mcuIsSlimeChunk(seed, cx, cz);
            badge.textContent = slime ? 'Schleim-Chunk!' : 'Kein Schleim-Chunk';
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
});

// ════════════════════════════════════════════════════════════════════════════
// Kreativ
// ════════════════════════════════════════════════════════════════════════════

const MCU_DYES = [
    { id: 'white', label: 'Weiß', hex: '#F9FFFE', firework: 0xF0F0F0 },
    { id: 'orange', label: 'Orange', hex: '#F9801D', firework: 0xEB8844 },
    { id: 'magenta', label: 'Magenta', hex: '#C74EBD', firework: 0xC354CD },
    { id: 'light_blue', label: 'Hellblau', hex: '#3AB3DA', firework: 0x6689D3 },
    { id: 'yellow', label: 'Gelb', hex: '#FED83D', firework: 0xDECF2A },
    { id: 'lime', label: 'Hellgrün', hex: '#80C71F', firework: 0x41CD34 },
    { id: 'pink', label: 'Rosa', hex: '#F38BAA', firework: 0xD88198 },
    { id: 'gray', label: 'Grau', hex: '#474F52', firework: 0x434343 },
    { id: 'light_gray', label: 'Hellgrau', hex: '#9D9D97', firework: 0xABABAB },
    { id: 'cyan', label: 'Türkis', hex: '#169C9C', firework: 0x287697 },
    { id: 'purple', label: 'Violett', hex: '#8932B8', firework: 0x7B2FBE },
    { id: 'blue', label: 'Blau', hex: '#3C44AA', firework: 0x253192 },
    { id: 'brown', label: 'Braun', hex: '#835432', firework: 0x51301A },
    { id: 'green', label: 'Grün', hex: '#5E7C16', firework: 0x3B511A },
    { id: 'red', label: 'Rot', hex: '#B02E26', firework: 0xB3312C },
    { id: 'black', label: 'Schwarz', hex: '#1D1D21', firework: 0x1E1B1B }
];

function mcuDye(id) {
    return MCU_DYES.find(d => d.id === id) || MCU_DYES[0];
}

function mcuDyeSwatches(name, selected, { multi = false } = {}) {
    const isSelected = (id) => multi ? selected.includes(id) : selected === id;
    return `<div class="mcu-dyes" data-dyes="${name}">${MCU_DYES.map(d => `
        <button type="button" class="mcu-dye ${isSelected(d.id) ? 'active' : ''}" data-dye="${d.id}" style="background:${d.hex}" title="${escapeAttr(d.label)}"></button>`).join('')}</div>`;
}

const MCU_VERSION_SWITCH = `
    <div class="mcu-segmented" data-cmd-version>
        <button type="button" data-value="new">Java 1.20.5+</button>
        <button type="button" data-value="legacy">Java 1.13 – 1.20.4</button>
    </div>`;

// ── Notenblöcke ─────────────────────────────────────────────────────────────

// octave = Oktave des tiefsten Tons (0 Klicks = Fis)
const MCU_NOTE_INSTRUMENTS = [
    { id: 'harp', label: 'Harfe / Klavier', block: 'jeder andere Block (z. B. Erde)', octave: 3 },
    { id: 'bass', label: 'Kontrabass', block: 'Holz', octave: 1 },
    { id: 'guitar', label: 'Gitarre', block: 'Wolle', octave: 2 },
    { id: 'flute', label: 'Flöte', block: 'Ton', octave: 4 },
    { id: 'bell', label: 'Glocke', block: 'Goldblock', octave: 5 },
    { id: 'chime', label: 'Glockenspiel', block: 'Packeis', octave: 5 },
    { id: 'xylophone', label: 'Xylophon', block: 'Knochenblock', octave: 5 },
    { id: 'iron_xylophone', label: 'Vibraphon', block: 'Eisenblock', octave: 3 },
    { id: 'cow_bell', label: 'Kuhglocke', block: 'Seelensand', octave: 4 },
    { id: 'didgeridoo', label: 'Didgeridoo', block: 'Kürbis', octave: 1 },
    { id: 'bit', label: 'Bit (8-Bit)', block: 'Smaragdblock', octave: 3 },
    { id: 'banjo', label: 'Banjo', block: 'Heuballen', octave: 3 },
    { id: 'pling', label: 'E-Piano (Pling)', block: 'Leuchtstein', octave: 3 },
    { id: 'basedrum', label: 'Basstrommel', block: 'Stein, Netherrack, Obsidian', percussion: true },
    { id: 'snare', label: 'Snare', block: 'Sand, Kies, Trockenbeton', percussion: true },
    { id: 'hat', label: 'Klicken (Hi-Hat)', block: 'Glas, Seelaterne', percussion: true }
];

const MCU_NOTE_NAMES = ['F♯', 'G', 'G♯', 'A', 'A♯', 'B', 'C', 'C♯', 'D', 'D♯', 'E', 'F'];
const MCU_WHITE_NOTES = [1, 3, 5, 6, 8, 10, 11, 13, 15, 17, 18, 20, 22, 23];

function mcuNoteName(clicks, instrument) {
    const name = MCU_NOTE_NAMES[clicks % 12];
    if (instrument?.percussion) return `Stufe ${clicks}`;
    return `${name}${(instrument?.octave ?? 3) + Math.floor((clicks + 6) / 12)}`;
}

const MCU_NOTE_SONGS = [
    { label: 'Alle meine Entchen', notes: [6, 8, 10, 11, 13, null, 13, null, 15, 15, 15, 15, 13, null, null, null, 15, 15, 15, 15, 13, null, null, null, 11, 11, 11, 11, 10, null, 10, null, 8, 8, 8, 8, 6] },
    { label: 'Ode an die Freude', notes: [10, 10, 11, 13, 13, 11, 10, 8, 6, 6, 8, 10, 10, null, 8, 8, null, null, 10, 10, 11, 13, 13, 11, 10, 8, 6, 6, 8, 10, 8, null, 6, 6] },
    { label: 'Morgen kommt der Weihnachtsmann', notes: [6, 6, 13, 13, 15, 15, 13, null, 11, 11, 10, 10, 8, 8, 6, null, 13, 13, 11, 11, 10, 10, 8, null, 13, 13, 11, 11, 10, 10, 8] },
    { label: 'Tonleiter', notes: [6, 8, 10, 11, 13, 15, 17, 18] }
];

async function mcuNoteSoundFile(instrumentId) {
    const events = await mcuLoadSoundEvents();
    const event = events.find(ev => ev.event === `block.note_block.${instrumentId}`);
    if (!event) throw new Error(`Sound für ${instrumentId} nicht gefunden`);
    return event.sounds[0];
}

async function mcuPlayNote(instrumentId, clicks, when = 0) {
    const sound = await mcuSoundBuffer(await mcuNoteSoundFile(instrumentId));
    const pitch = Math.pow(2, (clicks - 12) / 12);
    if (!sound.buffer) {
        return mcuPlaySound(await mcuNoteSoundFile(instrumentId), { pitch });
    }
    const ctx = mcuAudio();
    const source = ctx.createBufferSource();
    source.buffer = sound.buffer;
    source.playbackRate.value = pitch;
    const gain = ctx.createGain();
    gain.gain.value = 0.8;
    source.connect(gain).connect(ctx.destination);
    source.start(when || 0);
    return () => { try { source.stop(); } catch (_e) { /* schon fertig */ } };
}

mcuRegister({
    id: 'note-blocks',
    category: 'creative',
    icon: 'bi-music-note-beamed',
    name: 'Notenblock-Songs',
    desc: 'Töne mit echten Notenblock-Sounds ausprobieren, Melodien bauen und eine Bauanleitung erhalten.',
    keywords: 'notenblock noteblock musik song melodie klicks instrument redstone',
    render(body, state) {
        state.instrument = state.instrument || 'harp';
        state.song = state.song || [];
        state.record = state.record ?? true;
        state.delay = state.delay || 2;
        body.innerHTML = `
            <div class="mcu-card">
                <div class="mcu-chips" id="mcu-nb-instruments">
                    ${MCU_NOTE_INSTRUMENTS.map(inst => `<button type="button" class="mcu-chip" data-inst="${inst.id}">${escapeHtml(inst.label)}</button>`).join('')}
                </div>
                <p class="mcu-muted" id="mcu-nb-block"></p>
                <div class="mcu-piano-wrap"><div class="mcu-piano" id="mcu-nb-piano"></div></div>
                <div class="mcu-nb-current" id="mcu-nb-current">Klick auf eine Taste spielt den Ton.</div>
            </div>
            <div class="mcu-card">
                <div class="mcu-row mcu-wrap">
                    <label class="mcu-check"><input type="checkbox" id="mcu-nb-record"> Tasten in den Song aufnehmen</label>
                    <span class="mcu-grow"></span>
                    <label class="mcu-label" for="mcu-nb-delay">Verstärker</label>
                    <select id="mcu-nb-delay" class="mcu-input mcu-input-small">
                        ${[1, 2, 3, 4].map(d => `<option value="${d}">${d} Tick${d > 1 ? 's' : ''} (${(d / 10).toLocaleString('de-DE')} s)</option>`).join('')}
                    </select>
                    <select id="mcu-nb-presets" class="mcu-input mcu-input-small">
                        <option value="">Vorlage laden…</option>
                        ${MCU_NOTE_SONGS.map((s, i) => `<option value="${i}">${escapeHtml(s.label)}</option>`).join('')}
                    </select>
                </div>
                <div class="mcu-song" id="mcu-nb-song"></div>
                <div class="mcu-row mcu-wrap">
                    <button type="button" class="mcu-btn mcu-btn-primary" id="mcu-nb-play"><i class="bi bi-play-fill"></i> Abspielen</button>
                    <button type="button" class="mcu-btn" id="mcu-nb-rest"><i class="bi bi-pause"></i> Pause einfügen</button>
                    <button type="button" class="mcu-btn" id="mcu-nb-undo"><i class="bi bi-arrow-counterclockwise"></i> Letzte entfernen</button>
                    <button type="button" class="mcu-btn" id="mcu-nb-clear"><i class="bi bi-trash"></i> Leeren</button>
                </div>
            </div>
            ${mcuOutput('mcu-nb-plan', 'Bauanleitung', { save: true })}`;
        const piano = body.querySelector('#mcu-nb-piano');
        const songBox = body.querySelector('#mcu-nb-song');
        const current = body.querySelector('#mcu-nb-current');
        let stopPlayback = null;

        const instrument = () => MCU_NOTE_INSTRUMENTS.find(i => i.id === state.instrument);
        const renderPiano = () => {
            const inst = instrument();
            body.querySelectorAll('[data-inst]').forEach(b => b.classList.toggle('active', b.dataset.inst === state.instrument));
            body.querySelector('#mcu-nb-block').innerHTML = `Block unter dem Notenblock: <strong>${escapeHtml(inst.block)}</strong>${inst.percussion ? '' : ` · Tonumfang ${mcuNoteName(0, inst)} – ${mcuNoteName(24, inst)}`}`;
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
            const lines = [];
            let step = 0;
            for (const note of state.song) {
                step++;
                if (!note) {
                    lines.push(`${String(step).padStart(3)}. Pause (nur Verstärker)`);
                    continue;
                }
                const inst = MCU_NOTE_INSTRUMENTS.find(i => i.id === note.inst);
                lines.push(`${String(step).padStart(3)}. ${inst.label} – ${note.clicks}× klicken (${mcuNoteName(note.clicks, inst)}) – Block darunter: ${inst.block}`);
            }
            if (!lines.length) return 'Noch keine Töne – Aufnahme ist an, klick auf die Tasten oder lade eine Vorlage.';
            return [`Notenblöcke nacheinander mit Redstone-Verstärkern (${state.delay} Tick${state.delay > 1 ? 's' : ''}) verbinden:`, '', ...lines].join('\n');
        };
        const renderSong = () => {
            songBox.innerHTML = state.song.length
                ? state.song.map((note, i) => {
                    if (!note) return `<span class="mcu-song-note rest" data-step="${i}">·</span>`;
                    const inst = MCU_NOTE_INSTRUMENTS.find(x => x.id === note.inst);
                    return `<span class="mcu-song-note" data-step="${i}" title="${escapeAttr(inst.label)}">${note.clicks}<small>${escapeHtml(mcuNoteName(note.clicks, inst))}</small></span>`;
                }).join('')
                : '<span class="mcu-muted">Leer – nimm Töne mit dem Klavier auf.</span>';
            body.querySelector('#mcu-nb-plan').textContent = planText();
        };
        const playKey = async (clicks) => {
            const inst = instrument();
            current.innerHTML = `<strong>${clicks} Klicks</strong> · ${escapeHtml(mcuNoteName(clicks, inst))} · ${escapeHtml(inst.label)}`;
            try {
                await mcuPlayNote(inst.id, clicks);
            } catch (error) {
                showToast(String(error), 'error', 4000);
            }
            if (state.record) {
                state.song.push({ inst: inst.id, clicks });
                renderSong();
            }
        };
        const stop = () => {
            stopPlayback?.();
            stopPlayback = null;
            body.querySelector('#mcu-nb-play').innerHTML = '<i class="bi bi-play-fill"></i> Abspielen';
            songBox.querySelectorAll('.playing').forEach(n => n.classList.remove('playing'));
        };
        const play = async () => {
            if (stopPlayback) { stop(); return; }
            if (!state.song.length) return;
            const ctx = mcuAudio();
            const stepSeconds = state.delay / 10;
            const start = ctx.currentTime + 0.15;
            const stops = [];
            try {
                for (let i = 0; i < state.song.length; i++) {
                    const note = state.song[i];
                    if (note) stops.push(await mcuPlayNote(note.inst, note.clicks, start + i * stepSeconds));
                }
            } catch (error) {
                stops.forEach(s => s?.());
                showToast(String(error), 'error', 4000);
                return;
            }
            let frame = null;
            const highlight = () => {
                const step = Math.floor((ctx.currentTime - start) / stepSeconds);
                songBox.querySelectorAll('.mcu-song-note').forEach(n => n.classList.toggle('playing', Number(n.dataset.step) === step));
                if (step >= state.song.length) { stop(); return; }
                frame = requestAnimationFrame(highlight);
            };
            frame = requestAnimationFrame(highlight);
            stopPlayback = () => { stops.forEach(s => s?.()); cancelAnimationFrame(frame); };
            body.querySelector('#mcu-nb-play').innerHTML = '<i class="bi bi-stop-fill"></i> Stopp';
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
            playKey(Number(key.dataset.clicks));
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
            state.song = song.notes.map(clicks => clicks === null ? null : { inst: state.instrument, clicks });
            renderSong();
        });
        body.querySelector('#mcu-nb-play').addEventListener('click', play);
        body.querySelector('#mcu-nb-rest').addEventListener('click', () => { state.song.push(null); renderSong(); });
        body.querySelector('#mcu-nb-undo').addEventListener('click', () => { state.song.pop(); renderSong(); });
        body.querySelector('#mcu-nb-clear').addEventListener('click', () => { stop(); state.song = []; renderSong(); });
        body.querySelector('[data-save="mcu-nb-plan"]').addEventListener('click', () => mcuSave('notenblock-song.txt', { text: planText() }));
        renderPiano();
        renderSong();
        return stop;
    }
});

// ── Banner ──────────────────────────────────────────────────────────────────

// [Muster-ID, alter Code (bis 1.20.4), Name, braucht Bannervorlage]
const MCU_BANNER_PATTERNS = [
    ['stripe_bottom', 'bs', 'Streifen unten'], ['stripe_top', 'ts', 'Streifen oben'],
    ['stripe_left', 'ls', 'Streifen links'], ['stripe_right', 'rs', 'Streifen rechts'],
    ['stripe_center', 'cs', 'Mittelstreifen senkrecht'], ['stripe_middle', 'ms', 'Mittelstreifen waagerecht'],
    ['stripe_downright', 'drs', 'Schrägstreifen ↘'], ['stripe_downleft', 'dls', 'Schrägstreifen ↙'],
    ['small_stripes', 'ss', 'Feine Streifen'], ['cross', 'cr', 'Diagonales Kreuz'], ['straight_cross', 'sc', 'Kreuz'],
    ['triangle_bottom', 'bt', 'Dreieck unten'], ['triangle_top', 'tt', 'Dreieck oben'],
    ['triangles_bottom', 'bts', 'Zacken unten'], ['triangles_top', 'tts', 'Zacken oben'],
    ['diagonal_left', 'ld', 'Diagonal links oben'], ['diagonal_right', 'rud', 'Diagonal rechts oben'],
    ['diagonal_up_left', 'lud', 'Diagonal links unten'], ['diagonal_up_right', 'rd', 'Diagonal rechts unten'],
    ['circle', 'mc', 'Kreis'], ['rhombus', 'mr', 'Raute'],
    ['half_vertical', 'vh', 'Hälfte links'], ['half_vertical_right', 'vhr', 'Hälfte rechts'],
    ['half_horizontal', 'hh', 'Hälfte oben'], ['half_horizontal_bottom', 'hhb', 'Hälfte unten'],
    ['square_bottom_left', 'bl', 'Ecke unten links'], ['square_bottom_right', 'br', 'Ecke unten rechts'],
    ['square_top_left', 'tl', 'Ecke oben links'], ['square_top_right', 'tr', 'Ecke oben rechts'],
    ['border', 'bo', 'Rahmen'], ['curly_border', 'cbo', 'Welliger Rahmen', true],
    ['gradient', 'gra', 'Verlauf von oben'], ['gradient_up', 'gru', 'Verlauf von unten'],
    ['bricks', 'bri', 'Mauerwerk', true], ['globe', 'glb', 'Globus', true], ['creeper', 'cre', 'Creeper', true],
    ['skull', 'sku', 'Schädel', true], ['flower', 'flo', 'Blume', true], ['mojang', 'moj', 'Mojang-Logo', true],
    ['piglin', 'pig', 'Schnauze', true], ['flow', null, 'Fluss', true], ['guster', null, 'Böe', true]
].map(([id, legacy, label, needsItem = false]) => ({ id, legacy, label, needsItem }));

const MCU_BANNER_LEGACY_COLORS = MCU_DYES.map(d => d.id);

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
    const tex = (id) => mcuTextureCache.get(`entity/banner/${id}`);
    const background = mcuTextureCache.get('entity/banner/banner_base') || mcuTextureCache.get('entity/banner_base');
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
        const unsupported = valid.filter(l => !MCU_BANNER_PATTERNS.find(p => p.id === l.pattern).legacy);
        const patterns = valid.filter(l => !unsupported.includes(l))
            .map(l => `{Pattern:"${MCU_BANNER_PATTERNS.find(p => p.id === l.pattern).legacy}",Color:${MCU_BANNER_LEGACY_COLORS.indexOf(l.color)}}`).join(',');
        return {
            banner: `/give @p minecraft:${state.base}_banner{BlockEntityTag:{Patterns:[${patterns}]}}`,
            shield: `/give @p minecraft:shield{BlockEntityTag:{Base:${MCU_BANNER_LEGACY_COLORS.indexOf(state.base)},Patterns:[${patterns}]}}`,
            warning: unsupported.length ? 'Fluss und Böe gibt es erst ab 1.21 – sie fehlen im Befehl.' : ''
        };
    }
    const patterns = valid.map(l => `{pattern:"minecraft:${l.pattern}",color:"${l.color}"}`).join(',');
    return {
        banner: `/give @p minecraft:${state.base}_banner[minecraft:banner_patterns=[${patterns}]]`,
        shield: `/give @p minecraft:shield[minecraft:base_color="${state.base}",minecraft:banner_patterns=[${patterns}]]`,
        warning: ''
    };
}

mcuRegister({
    id: 'banner',
    category: 'creative',
    icon: 'bi-flag-fill',
    name: 'Banner-Designer',
    desc: 'Banner aus Mustern und Farben gestalten – mit Vorschau und /give-Befehl für Banner und Schild.',
    keywords: 'banner muster pattern schild shield webstuhl loom wappen',
    render(body, state) {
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
                        <h4>Grundfarbe</h4>
                        <div id="mcu-bn-base"></div>
                    </div>
                    <div class="mcu-card">
                        <div class="mcu-row"><h4 class="mcu-grow">Ebenen</h4><button type="button" class="mcu-btn mcu-btn-small" id="mcu-bn-add"><i class="bi bi-plus"></i> Ebene</button></div>
                        <div id="mcu-bn-layers" class="mcu-layers"></div>
                    </div>
                    <div class="mcu-card">
                        <h4 id="mcu-bn-edit-title">Muster</h4>
                        <div id="mcu-bn-colors"></div>
                        <div id="mcu-bn-patterns" class="mcu-pattern-grid"></div>
                    </div>
                </div>
            </div>
            <div class="mcu-card">
                ${MCU_VERSION_SWITCH}
                ${mcuOutput('mcu-bn-banner', 'Banner')}
                ${mcuOutput('mcu-bn-shield', 'Schild')}
                <p class="mcu-muted" id="mcu-bn-warning"></p>
            </div>`;
        const preview = body.querySelector('#mcu-bn-preview');
        let ready = false;

        const renderPatterns = () => {
            const layer = state.layers[state.selected];
            const box = body.querySelector('#mcu-bn-patterns');
            body.querySelector('#mcu-bn-edit-title').textContent = layer ? `Ebene ${state.selected + 1}: Muster und Farbe` : 'Ebene auswählen';
            body.querySelector('#mcu-bn-colors').innerHTML = layer ? mcuDyeSwatches('layer', layer.color) : '';
            box.innerHTML = MCU_BANNER_PATTERNS.filter(p => !ready || mcuTextureCache.get(`entity/banner/${p.id}`)).map(p => `
                <button type="button" class="mcu-pattern ${layer?.pattern === p.id ? 'active' : ''}" data-pattern="${p.id}" title="${escapeAttr(p.label)}${p.needsItem ? ' (braucht Bannervorlage)' : ''}">
                    <canvas width="20" height="40"></canvas>
                    ${p.needsItem ? '<i class="bi bi-star-fill"></i>' : ''}
                </button>`).join('');
            if (ready) {
                box.querySelectorAll('[data-pattern]').forEach(btn => {
                    mcuDrawBanner(btn.querySelector('canvas'), 'gray', [{ pattern: btn.dataset.pattern, color: 'white' }]);
                });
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
            box.innerHTML = state.layers.length ? state.layers.map((layer, i) => {
                const pattern = MCU_BANNER_PATTERNS.find(p => p.id === layer.pattern);
                return `
                    <div class="mcu-layer ${i === state.selected ? 'active' : ''}" data-layer="${i}">
                        <span class="mcu-swatch" style="background:${mcuDye(layer.color).hex}"></span>
                        <span class="mcu-grow">${i + 1}. ${escapeHtml(pattern?.label || layer.pattern)} <small class="mcu-muted">${escapeHtml(mcuDye(layer.color).label)}</small></span>
                        <button type="button" class="mcu-icon-btn" data-move="${i}" data-dir="-1" title="Nach oben" ${i === 0 ? 'disabled' : ''}><i class="bi bi-chevron-up"></i></button>
                        <button type="button" class="mcu-icon-btn" data-move="${i}" data-dir="1" title="Nach unten" ${i === state.layers.length - 1 ? 'disabled' : ''}><i class="bi bi-chevron-down"></i></button>
                        <button type="button" class="mcu-icon-btn" data-delete="${i}" title="Entfernen"><i class="bi bi-trash"></i></button>
                    </div>`;
            }).join('') : '<p class="mcu-muted">Keine Ebenen – nur die Grundfarbe.</p>';
        };
        const update = () => {
            body.querySelector('#mcu-bn-base').innerHTML = mcuDyeSwatches('base', state.base);
            body.querySelectorAll('[data-cmd-version] button').forEach(b => b.classList.toggle('active', b.dataset.value === state.version));
            renderLayers();
            renderPatterns();
            if (ready) mcuDrawBanner(preview, state.base, state.layers);
            const count = state.layers.length;
            body.querySelector('#mcu-bn-count').textContent = count > 6 ? `${count} Ebenen – am Webstuhl gehen nur 6, per Befehl bis zu 16.` : `${count} von 6 Ebenen (Webstuhl)`;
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
        mcuEnsureTextures(mcuBannerTexturePaths()).then(() => {
            if (cancelled) return;
            ready = true;
            if (!mcuTextureCache.get('entity/banner/base')) {
                preview.replaceWith(Object.assign(document.createElement('div'), { className: 'mcu-error', textContent: 'Banner-Texturen konnten nicht aus dem Spiel gelesen werden.' }));
            }
            update();
        });
        return () => { cancelled = true; };
    }
});

// ── Feuerwerk ───────────────────────────────────────────────────────────────

const MCU_FIREWORK_SHAPES = [
    { id: 'small_ball', legacy: 0, label: 'Kleine Kugel', ingredient: '–' },
    { id: 'large_ball', legacy: 1, label: 'Große Kugel', ingredient: 'Feuerkugel' },
    { id: 'star', legacy: 2, label: 'Stern', ingredient: 'Goldklumpen' },
    { id: 'creeper', legacy: 3, label: 'Creeper', ingredient: 'Kopf' },
    { id: 'burst', legacy: 4, label: 'Explosion', ingredient: 'Feder' }
];

function mcuFireworkNbt(state, legacy) {
    const ints = (ids) => `[I;${ids.map(id => mcuDye(id).firework).join(',')}]`;
    const explosions = state.explosions.map(ex => {
        const shape = MCU_FIREWORK_SHAPES.find(s => s.id === ex.shape);
        if (legacy) {
            const parts = [`Type:${shape.legacy}`];
            if (ex.colors.length) parts.push(`Colors:${ints(ex.colors)}`);
            if (ex.fades.length) parts.push(`FadeColors:${ints(ex.fades)}`);
            if (ex.trail) parts.push('Trail:1b');
            if (ex.twinkle) parts.push('Flicker:1b');
            return `{${parts.join(',')}}`;
        }
        const parts = [`shape:"${ex.shape}"`];
        if (ex.colors.length) parts.push(`colors:${ints(ex.colors)}`);
        if (ex.fades.length) parts.push(`fade_colors:${ints(ex.fades)}`);
        if (ex.trail) parts.push('has_trail:true');
        if (ex.twinkle) parts.push('has_twinkle:true');
        return `{${parts.join(',')}}`;
    }).join(',');
    return legacy
        ? `{Flight:${state.flight},Explosions:[${explosions}]}`
        : `{flight_duration:${state.flight},explosions:[${explosions}]}`;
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

/** Partikel-Geschwindigkeiten für eine Explosionsform. */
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
        face.forEach((row, y) => [...row].forEach((c, x) => {
            if (c === 'X') list.push([(x - 3.5) * 0.75, (y - 3.5) * 0.75]);
        }));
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

/** Animierte Vorschau: Rakete steigt auf und explodiert mit allen Explosionen. */
function mcuStartFireworkPreview(canvas, getState) {
    const ctx = canvas.getContext('2d');
    let particles = [];
    let rocket = null;
    let frame = null;
    let wait = 20;
    const hex = (id) => mcuDye(id).hex;
    const launch = () => {
        const state = getState();
        rocket = { x: canvas.width / 2 + (Math.random() - 0.5) * 80, y: canvas.height, vy: -4.2 - state.flight * 0.9, life: 34 + state.flight * 14 };
    };
    const explode = (x, y) => {
        const state = getState();
        for (const ex of state.explosions) {
            const colors = ex.colors.length ? ex.colors : ['white'];
            for (const [vx, vy] of mcuFireworkVelocities(ex.shape)) {
                particles.push({
                    x, y, vx, vy, age: 0, life: 55 + Math.random() * 20,
                    color: hex(colors[Math.floor(Math.random() * colors.length)]),
                    fade: ex.fades.length ? hex(ex.fades[Math.floor(Math.random() * ex.fades.length)]) : null,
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
            ctx.fillStyle = 'rgba(255, 200, 120, 0.4)';
            ctx.fillRect(rocket.x - 1, rocket.y + 3, 2, 6);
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
            const color = p.fade && p.age > p.life * 0.55 ? p.fade : p.color;
            const alpha = (1 - p.age / p.life) * (p.twinkle && Math.random() < 0.4 ? 0.2 : 1);
            ctx.globalAlpha = alpha;
            ctx.fillStyle = color;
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
    return {
        fire: () => { if (!rocket) launch(); },
        stop: () => cancelAnimationFrame(frame)
    };
}

mcuRegister({
    id: 'firework',
    category: 'creative',
    icon: 'bi-fire',
    name: 'Feuerwerk-Designer',
    desc: 'Feuerwerksraketen mit Formen, Farben und Effekten gestalten – animierte Vorschau inklusive.',
    keywords: 'feuerwerk firework rakete rocket stern explosion silvester',
    render(body, state) {
        state.flight = state.flight || 2;
        state.version = state.version || 'new';
        state.explosions = state.explosions || [{ shape: 'large_ball', colors: ['red', 'yellow'], fades: ['orange'], trail: true, twinkle: false }];
        body.innerHTML = `
            <div class="mcu-firework-layout">
                <div class="mcu-card mcu-center">
                    <canvas id="mcu-fw-canvas" width="360" height="300" class="mcu-firework-canvas"></canvas>
                    <button type="button" class="mcu-btn" id="mcu-fw-fire"><i class="bi bi-rocket-takeoff"></i> Zünden</button>
                </div>
                <div class="mcu-card">
                    <div class="mcu-row">
                        <label class="mcu-label">Flugdauer</label>
                        <div class="mcu-segmented" id="mcu-fw-flight">
                            ${[1, 2, 3].map(f => `<button type="button" data-value="${f}">${f}</button>`).join('')}
                        </div>
                    </div>
                    <div id="mcu-fw-explosions"></div>
                    <button type="button" class="mcu-btn mcu-btn-small" id="mcu-fw-add"><i class="bi bi-plus"></i> Explosion hinzufügen</button>
                </div>
            </div>
            <div class="mcu-card">
                ${MCU_VERSION_SWITCH}
                ${mcuOutput('mcu-fw-give', '16 Raketen geben')}
                ${mcuOutput('mcu-fw-summon', 'Sofort zünden (/summon)')}
                <p class="mcu-muted" id="mcu-fw-recipe"></p>
            </div>`;
        const box = body.querySelector('#mcu-fw-explosions');
        const renderExplosions = () => {
            box.innerHTML = state.explosions.map((ex, i) => `
                <div class="mcu-explosion" data-explosion="${i}">
                    <div class="mcu-row">
                        <strong class="mcu-grow">Explosion ${i + 1}</strong>
                        ${state.explosions.length > 1 ? `<button type="button" class="mcu-icon-btn" data-remove="${i}" title="Entfernen"><i class="bi bi-trash"></i></button>` : ''}
                    </div>
                    <div class="mcu-chips">${MCU_FIREWORK_SHAPES.map(s => `<button type="button" class="mcu-chip ${s.id === ex.shape ? 'active' : ''}" data-shape="${s.id}">${escapeHtml(s.label)}</button>`).join('')}</div>
                    <div class="mcu-label">Farben</div>
                    ${mcuDyeSwatches('colors', ex.colors, { multi: true })}
                    <div class="mcu-label">Verblassen zu</div>
                    ${mcuDyeSwatches('fades', ex.fades, { multi: true })}
                    <div class="mcu-checks mcu-checks-inline">
                        <label><input type="checkbox" data-flag="trail" ${ex.trail ? 'checked' : ''}> Schweif (Diamant)</label>
                        <label><input type="checkbox" data-flag="twinkle" ${ex.twinkle ? 'checked' : ''}> Funkeln (Leuchtsteinstaub)</label>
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
                const extras = [shape.ingredient !== '–' ? shape.ingredient : null, ex.trail ? 'Diamant' : null, ex.twinkle ? 'Leuchtsteinstaub' : null].filter(Boolean);
                return `Stern ${i + 1}: Schwarzpulver + ${ex.colors.length || 1} Farbstoff(e)${extras.length ? ' + ' + extras.join(' + ') : ''}${ex.fades.length ? `, danach mit ${ex.fades.length} Farbstoff(en) zum Verblassen kombinieren` : ''}`;
            });
            body.querySelector('#mcu-fw-recipe').textContent = `Handwerk: Papier + ${state.flight}× Schwarzpulver + Feuerwerksstern(e). ${stars.join(' · ')}`;
        };
        box.addEventListener('click', (e) => {
            const card = e.target.closest('[data-explosion]');
            if (!card) return;
            const ex = state.explosions[Number(card.dataset.explosion)];
            const remove = e.target.closest('[data-remove]');
            const shape = e.target.closest('[data-shape]');
            const dye = e.target.closest('[data-dye]');
            if (remove) {
                state.explosions.splice(Number(remove.dataset.remove), 1);
            } else if (shape) {
                ex.shape = shape.dataset.shape;
            } else if (dye) {
                const list = ex[dye.closest('[data-dyes]').dataset.dyes];
                const index = list.indexOf(dye.dataset.dye);
                if (index >= 0) list.splice(index, 1);
                else if (list.length < 8) list.push(dye.dataset.dye);
            } else {
                return;
            }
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
});
