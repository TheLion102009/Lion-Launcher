/**
 * MC Utilities – Texturen, Item-Katalog und Item-Icons.
 *
 * Blöcke werden aus ihren echten Modellteilen gezeichnet: jede Fläche eines Quaders wird mit
 * der Inventar-Drehung des Modells (display.gui) projiziert und per Affin-Transformation mit
 * dem passenden UV-Ausschnitt der Textur bemalt. So sehen Ambosse, Treppen, Zäune, Knöpfe
 * usw. aus wie im Spiel – statt alles als Würfel zu zeichnen.
 */

// ── Texturen ────────────────────────────────────────────────────────────────

/** "version|pfad" → Image oder null (fehlt) */
const mcuTextureCache = new Map();
const mcuTexturePromises = new Map();
/** Selbst gezeichnete Texturen (Resource-Pack-Creator): pfad → Canvas */
const mcuTextureOverrides = new Map();

function mcuTextureKey(version, path) {
    return `${version || ''}|${path}`;
}

/** Lädt Texturen einer Version (ohne Version: neueste vorhandene); fehlende werden als null gemerkt. */
async function mcuEnsureTextures(version, paths) {
    const unique = [...new Set(paths.filter(Boolean))];
    const missing = unique.filter(p => !mcuTextureCache.has(mcuTextureKey(version, p)) && !mcuTexturePromises.has(mcuTextureKey(version, p)));
    for (let i = 0; i < missing.length; i += 300) {
        const chunk = missing.slice(i, i + 300);
        const promise = invoke('mcutils_textures', { version: version || null, paths: chunk })
            .then(urls => Promise.all(chunk.map(async path => {
                const url = urls?.[path];
                let img = null;
                try {
                    img = url ? await mcuLoadImage(url) : null;
                } catch (_e) { /* fehlt */ }
                mcuTextureCache.set(mcuTextureKey(version, path), img);
            })))
            .catch(() => chunk.forEach(path => mcuTextureCache.set(mcuTextureKey(version, path), null)))
            .finally(() => chunk.forEach(path => mcuTexturePromises.delete(mcuTextureKey(version, path))));
        chunk.forEach(path => mcuTexturePromises.set(mcuTextureKey(version, path), promise));
    }
    await Promise.all(unique.map(p => mcuTexturePromises.get(mcuTextureKey(version, p))).filter(Boolean));
}

/** Textur (oder eigene Version davon) – null, wenn nicht vorhanden. */
function mcuTexture(version, path, { overrides = false } = {}) {
    if (overrides && mcuTextureOverrides.has(path)) return mcuTextureOverrides.get(path);
    return mcuTextureCache.get(mcuTextureKey(version, path)) || null;
}

// ── Item-Katalog ────────────────────────────────────────────────────────────

const mcuCatalogPromises = new Map();

/** Alle Items einer Version (ohne Version: neueste vorhandene). */
function mcuLoadCatalog(version = null) {
    const key = version || '';
    if (!mcuCatalogPromises.has(key)) {
        const promise = invoke('mcutils_item_catalog', { language: mcuGameLanguage(), version: version || null });
        promise.catch(() => mcuCatalogPromises.delete(key));
        mcuCatalogPromises.set(key, promise);
    }
    return mcuCatalogPromises.get(key);
}

/** Alle Texturen, die ein Item-Icon benutzt (für den Resource-Pack-Creator und zum Vorladen). */
function mcuItemTextures(item) {
    const icon = item.icon || {};
    if (icon.kind === 'flat') return [icon.texture, icon.overlay].filter(Boolean);
    if (icon.kind === 'model') {
        const paths = new Set();
        for (const element of icon.elements) for (const face of Object.values(element.faces)) paths.add(face.texture);
        return [...paths];
    }
    // Per Code gezeichnete Items (Shulker-Kisten …): Blocktextur als Ersatz
    return [`block/${item.id}`];
}

// ── Färbung (Gras, Laub, Tränke, Lederrüstung) ──────────────────────────────

const MCU_ITEM_TINTS = {
    grass_block: '#91BD59', short_grass: '#91BD59', tall_grass: '#91BD59', fern: '#91BD59', large_fern: '#91BD59',
    sugar_cane: '#91BD59', oak_leaves: '#59AE30', jungle_leaves: '#59AE30', acacia_leaves: '#59AE30',
    dark_oak_leaves: '#59AE30', mangrove_leaves: '#8DB127', birch_leaves: '#80A755', spruce_leaves: '#619961',
    vine: '#59AE30', lily_pad: '#208030', melon_stem: '#71C35C', pumpkin_stem: '#71C35C'
};

const MCU_FLAT_TINTS = {
    'item/potion_overlay': '#385DC6', 'item/splash_potion_overlay': '#385DC6', 'item/lingering_potion_overlay': '#385DC6',
    'item/tipped_arrow_head': '#385DC6', 'item/leather_helmet': '#A06540', 'item/leather_chestplate': '#A06540',
    'item/leather_leggings': '#A06540', 'item/leather_boots': '#A06540', 'item/leather_horse_armor': '#A06540',
    'block/grass': '#91BD59', 'block/short_grass': '#91BD59', 'block/fern': '#91BD59', 'block/vine': '#59AE30',
    'block/lily_pad': '#208030', 'block/tall_grass_top': '#91BD59', 'block/large_fern_top': '#91BD59'
};

/** Erstes Animationsbild einer Textur, gefärbt und abgedunkelt (zwischengespeichert). */
const mcuShadedCache = new Map();

function mcuShadedTexture(img, key, tint, shade) {
    // Eigene Texturen (Canvas) tragen eine Revision, damit Änderungen sofort sichtbar werden
    const revision = img.mcuRevision || 0;
    const cacheKey = `${key}|${tint || ''}|${shade}`;
    const cached = mcuShadedCache.get(cacheKey);
    if (cached && cached.source === img && cached.revision === revision) return cached.canvas;
    const w = img.width;
    const h = Math.min(img.height, w);
    const canvas = document.createElement('canvas');
    canvas.width = w;
    canvas.height = h;
    const ctx = canvas.getContext('2d');
    ctx.imageSmoothingEnabled = false;
    ctx.drawImage(img, 0, 0, w, h, 0, 0, w, h);
    if (tint) {
        ctx.globalCompositeOperation = 'multiply';
        ctx.fillStyle = tint;
        ctx.fillRect(0, 0, w, h);
        ctx.globalCompositeOperation = 'destination-in';
        ctx.drawImage(img, 0, 0, w, h, 0, 0, w, h);
    }
    if (shade < 1) {
        ctx.globalCompositeOperation = 'source-atop';
        ctx.fillStyle = `rgba(0, 0, 0, ${1 - shade})`;
        ctx.fillRect(0, 0, w, h);
    }
    ctx.globalCompositeOperation = 'source-over';
    if (mcuShadedCache.size > 4000) mcuShadedCache.clear();
    mcuShadedCache.set(cacheKey, { source: img, revision, canvas });
    return canvas;
}

// ── 3D-Projektion ───────────────────────────────────────────────────────────

const MCU_DEG = Math.PI / 180;

function mcuRotateAxis([x, y, z], axis, degrees) {
    const a = degrees * MCU_DEG;
    const c = Math.cos(a);
    const s = Math.sin(a);
    if (axis === 'x') return [x, y * c - z * s, y * s + z * c];
    if (axis === 'y') return [x * c + z * s, y, -x * s + z * c];
    return [x * c - y * s, x * s + y * c, z];
}

/** Rotation wie Minecrafts rotationXYZ: erst Z, dann Y, dann X. */
function mcuRotateXYZ(v, [rx, ry, rz]) {
    return mcuRotateAxis(mcuRotateAxis(mcuRotateAxis(v, 'z', rz), 'y', ry), 'x', rx);
}

/** Drehung eines einzelnen Modellteils (z. B. 45° bei Pflanzen, 22.5° bei Schildern). */
function mcuElementRotate(point, rotation, { normal = false } = {}) {
    if (!rotation) return point;
    const origin = normal ? [0, 0, 0] : rotation.origin;
    let p = [point[0] - origin[0], point[1] - origin[1], point[2] - origin[2]];
    if (rotation.rescale && !normal) {
        const factor = 1 / Math.cos(Math.abs(rotation.angle) * MCU_DEG);
        p = p.map((v, i) => (['x', 'y', 'z'][i] === rotation.axis ? v : v * factor));
    }
    p = mcuRotateAxis(p, rotation.axis, rotation.angle);
    return [p[0] + origin[0], p[1] + origin[1], p[2] + origin[2]];
}

/** Ecken einer Fläche (oben links, oben rechts, unten rechts, unten links von außen gesehen). */
function mcuFaceCorners(dir, [x0, y0, z0], [x1, y1, z1]) {
    switch (dir) {
        case 'north': return [[x1, y1, z0], [x0, y1, z0], [x0, y0, z0], [x1, y0, z0]];
        case 'south': return [[x0, y1, z1], [x1, y1, z1], [x1, y0, z1], [x0, y0, z1]];
        case 'west': return [[x0, y1, z0], [x0, y1, z1], [x0, y0, z1], [x0, y0, z0]];
        case 'east': return [[x1, y1, z1], [x1, y1, z0], [x1, y0, z0], [x1, y0, z1]];
        case 'up': return [[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]];
        default: return [[x0, y0, z1], [x1, y0, z1], [x1, y0, z0], [x0, y0, z0]];
    }
}

const MCU_FACE_NORMALS = {
    north: [0, 0, -1], south: [0, 0, 1], west: [-1, 0, 0], east: [1, 0, 0], up: [0, 1, 0], down: [0, -1, 0]
};

/** Standard-UV einer Fläche (wie Minecraft, wenn im Modell keins steht). */
function mcuDefaultUv(dir, [x0, y0, z0], [x1, y1, z1]) {
    switch (dir) {
        case 'down': return [x0, 16 - z1, x1, 16 - z0];
        case 'up': return [x0, z0, x1, z1];
        case 'north': return [16 - x1, 16 - y1, 16 - x0, 16 - y0];
        case 'south': return [x0, 16 - y1, x1, 16 - y0];
        case 'west': return [z0, 16 - y1, z1, 16 - y0];
        default: return [16 - z1, 16 - y1, 16 - z0, 16 - y0];
    }
}

/** Ein Würfel mit überall derselben Textur (Ersatz für Items ohne Modell). */
function mcuCubeModel(texture) {
    const faces = {};
    for (const dir of Object.keys(MCU_FACE_NORMALS)) faces[dir] = { texture };
    return { kind: 'model', elements: [{ from: [0, 0, 0], to: [16, 16, 16], faces }], gui: { rotation: [30, 225, 0], translation: [0, 0, 0], scale: [0.625, 0.625, 0.625] } };
}

function mcuDrawModel(ctx, size, model, textureOf, tintColor) {
    const gui = model.gui || { rotation: [30, 225, 0], translation: [0, 0, 0], scale: [0.625, 0.625, 0.625] };
    const unit = size / 16;
    const project = (point, rotation) => {
        const p = mcuElementRotate(point, rotation);
        let v = [(p[0] - 8) * gui.scale[0], (p[1] - 8) * gui.scale[1], (p[2] - 8) * gui.scale[2]];
        v = mcuRotateXYZ(v, gui.rotation);
        v = [v[0] + gui.translation[0], v[1] + gui.translation[1], v[2] + gui.translation[2]];
        return { x: size / 2 + v[0] * unit, y: size / 2 - v[1] * unit, z: v[2] };
    };

    const faces = [];
    model.elements.forEach((element) => {
        for (const [dir, face] of Object.entries(element.faces)) {
            const normal = mcuRotateXYZ(mcuElementRotate(MCU_FACE_NORMALS[dir], element.rotation, { normal: true }), gui.rotation);
            if (normal[2] <= 1e-4) continue; // zeigt vom Betrachter weg
            const img = textureOf(face.texture);
            if (!img) continue;
            const corners = mcuFaceCorners(dir, element.from, element.to).map(p => project(p, element.rotation));
            const depth = corners.reduce((sum, c) => sum + c.z, 0) / 4;
            // Licht wie im Inventar: oben hell, links mittel, rechts dunkler
            const shade = dir === 'up' ? 1 : dir === 'down' ? 0.5 : (normal[0] < 0 ? 0.8 : 0.6);
            faces.push({ dir, face, element, corners, depth, img, shade });
        }
    });
    faces.sort((a, b) => a.depth - b.depth);

    ctx.save();
    ctx.imageSmoothingEnabled = false;
    for (const { dir, face, element, corners, img, shade } of faces) {
        const tex = mcuShadedTexture(img, face.texture, face.tint ? tintColor : null, shade);
        const scale = tex.width / 16;
        const [u0, v0, u1, v1] = face.uv || mcuDefaultUv(dir, element.from, element.to);
        if (u0 === u1 || v0 === v1) continue;
        const k = ((((face.rotation || 0) / 90) % 4) + 4) % 4;
        const P = corners;
        let A = P[k % 4];
        let B = P[(k + 1) % 4];
        let D = P[(k + 3) % 4];
        // Minimal vergrößern, damit zwischen den Flächen keine Lücken aufblitzen
        const cx = (B.x + D.x) / 2;
        const cy = (B.y + D.y) / 2;
        const grow = (p) => ({ x: p.x + (p.x - cx) * 0.03, y: p.y + (p.y - cy) * 0.03 });
        A = grow(A);
        B = grow(B);
        D = grow(D);
        const du = (u1 - u0) * scale;
        const dv = (v1 - v0) * scale;
        const a = (B.x - A.x) / du;
        const b = (B.y - A.y) / du;
        const c = (D.x - A.x) / dv;
        const d = (D.y - A.y) / dv;
        const e = A.x - a * u0 * scale - c * v0 * scale;
        const f = A.y - b * u0 * scale - d * v0 * scale;
        const sx = Math.min(u0, u1) * scale;
        const sy = Math.min(v0, v1) * scale;
        const sw = Math.abs(du);
        const sh = Math.abs(dv);
        ctx.setTransform(a, b, c, d, e, f);
        ctx.drawImage(tex, sx, sy, sw, sh, sx, sy, sw, sh);
    }
    ctx.restore();
}

function mcuDrawFlat(ctx, size, layers) {
    const pad = Math.round(size * 0.06);
    ctx.imageSmoothingEnabled = false;
    for (const { img, path } of layers) {
        if (!img) continue;
        const tex = mcuShadedTexture(img, path, MCU_FLAT_TINTS[path] || null, 1);
        ctx.drawImage(tex, pad, pad, size - pad * 2, size - pad * 2);
    }
}

/**
 * Zeichnet ein Item-Icon in ein Canvas. Gibt false zurück, wenn Texturen fehlen.
 * options.version: Texturen dieser Version; options.overrides: eigene Texturen verwenden.
 */
function mcuDrawItem(canvas, item, { version = null, overrides = false } = {}) {
    const ctx = canvas.getContext('2d');
    const size = canvas.width;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, size, size);
    const textureOf = (path) => mcuTexture(version, path, { overrides });
    let icon = item.icon || {};
    if (icon.kind === 'flat') {
        const base = textureOf(icon.texture);
        if (!base) return false;
        mcuDrawFlat(ctx, size, [icon.texture, icon.overlay].filter(Boolean).map(path => ({ path, img: textureOf(path) })));
        return true;
    }
    if (icon.kind !== 'model') {
        if (!textureOf(`block/${item.id}`)) return mcuDrawPlaceholder(ctx, size, item);
        icon = mcuCubeModel(`block/${item.id}`);
    }
    mcuDrawModel(ctx, size, icon, textureOf, MCU_ITEM_TINTS[item.id] || '#91BD59');
    return true;
}

/** Ersatz-Icon mit dem Anfangsbuchstaben (z. B. für Banner, Köpfe, Truhen). */
function mcuDrawPlaceholder(ctx, size, item) {
    ctx.fillStyle = 'rgba(255, 255, 255, 0.08)';
    ctx.fillRect(size * 0.15, size * 0.15, size * 0.7, size * 0.7);
    ctx.fillStyle = 'rgba(255, 255, 255, 0.55)';
    ctx.font = `bold ${Math.round(size * 0.4)}px sans-serif`;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.fillText((item.name || item.id || '?').charAt(0).toUpperCase(), size / 2, size / 2 + 1);
    return false;
}

/**
 * Item-Raster mit verzögert geladenen Icons (nur sichtbare Einträge werden gezeichnet).
 * Gibt { setFilter, redraw, destroy } zurück.
 */
function mcuItemGrid(grid, items, { version = null, overrides = false, onSelect, marked = () => false, root = null } = {}) {
    grid.innerHTML = items.map((item, i) => `
        <button type="button" class="mcu-item ${marked(item) ? 'marked' : ''}" data-index="${i}" data-search="${escapeAttr(`${item.id} ${item.name} ${item.english}`.toLowerCase())}" title="minecraft:${item.id}">
            <canvas width="64" height="64"></canvas>
            <span>${escapeHtml(item.name)}</span>
            <small>${item.id}</small>
        </button>`).join('');
    let cancelled = false;
    const pending = new Set();
    let scheduled = false;
    const draw = async () => {
        scheduled = false;
        const batch = [...pending];
        pending.clear();
        await mcuEnsureTextures(version, batch.flatMap(({ item }) => mcuItemTextures(item)));
        if (cancelled) return;
        for (const { item, el } of batch) {
            el.classList.toggle('no-icon', !mcuDrawItem(el.querySelector('canvas'), item, { version, overrides }));
        }
    };
    const queue = (el) => {
        pending.add({ item: items[Number(el.dataset.index)], el });
        if (!scheduled) {
            scheduled = true;
            setTimeout(draw, 30);
        }
    };
    const observer = new IntersectionObserver(entries => {
        for (const entry of entries) {
            if (!entry.isIntersecting) continue;
            observer.unobserve(entry.target);
            queue(entry.target);
        }
    }, { root: root || document.getElementById('mcu-panel'), rootMargin: '300px' });
    grid.querySelectorAll('.mcu-item').forEach(el => observer.observe(el));
    grid.addEventListener('click', (e) => {
        const el = e.target.closest('.mcu-item');
        if (!el) return;
        grid.querySelectorAll('.mcu-item.active').forEach(a => a.classList.remove('active'));
        el.classList.add('active');
        onSelect?.(items[Number(el.dataset.index)], el);
    });
    return {
        setFilter(query) {
            const q = query.trim().toLowerCase().replace(/^minecraft:/, '');
            let visible = 0;
            grid.querySelectorAll('.mcu-item').forEach(el => {
                const match = !q || el.dataset.search.includes(q);
                el.hidden = !match;
                if (match) visible++;
            });
            return visible;
        },
        /** Einzelnes Item neu zeichnen (z. B. nach dem Bearbeiten einer Textur). */
        redraw(item) {
            const index = items.indexOf(item);
            const el = grid.querySelector(`.mcu-item[data-index="${index}"]`);
            if (el) mcuDrawItem(el.querySelector('canvas'), item, { version, overrides });
        },
        mark(item, value) {
            grid.querySelector(`.mcu-item[data-index="${items.indexOf(item)}"]`)?.classList.toggle('marked', value);
        },
        destroy() {
            cancelled = true;
            observer.disconnect();
        }
    };
}
