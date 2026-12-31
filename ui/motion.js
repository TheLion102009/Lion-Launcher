// Bewegung der Oberfläche: gleitende Tab-Pille, Schalter, "Halten zum Bestätigen", Menüs, Fenster.
// Alles hier arbeitet über Klassen/Attribute im HTML und braucht keinen Aufruf beim Rendern –
// die Ansichten in app.js werden ständig per innerHTML neu aufgebaut.

const Motion = (() => {
    const reduced = window.matchMedia('(prefers-reduced-motion: reduce)');
    /** Wie die Fenster von iOS: startet zügig und läuft weich aus. */
    const EASE = 'cubic-bezier(0.32, 0.72, 0, 1)';

    // ── Tab-Pille ────────────────────────────────────────────────────────────
    // Hinter dem aktiven Tab liegt eine Pille, die zum neuen Tab gleitet. Ihre vordere Kante ist
    // schneller als die hintere, dadurch streckt sie sich unterwegs.

    /** Behälter → Tabs darin. Der aktive Tab trägt die Klasse `active`. */
    const TAB_BARS = [
        ['.sidebar', '.nav-item'],
        ['.main-category-tabs', '.main-category-tab'],
        ['.segmented', '.segmented > button'],
        ['.server-tab-inner', '.server-detail-tab'],
        ['.settings-nav', '.settings-tab'],
        ['.mcu-tool-list', '.mcu-tool-btn'],
        ['.mcu-subtabs', 'button'],
        ['.mcu-segmented', 'button'],
        ['.mcu-tabs', 'button']
    ];
    const bars = new Map();
    /** Letzte Lage je Leiste: Wird sie neu gerendert, gleitet die neue Pille von dort los. */
    const lastPlace = new Map();
    const REUSE_PLACE_MS = 400;

    function placePill(bar, { animate = true } = {}) {
        const state = bars.get(bar);
        if (!state.pill.isConnected) {
            // Die Tabs wurden per innerHTML ersetzt
            bar.prepend(state.pill);
            state.pill.getBoundingClientRect();
        }
        const active = [...bar.querySelectorAll(state.tabs)].find(tab => tab.classList.contains('active'));
        if (!active || !active.offsetWidth) {
            state.pill.style.opacity = '0';
            state.place = null;
            return;
        }
        let left = 0;
        let top = 0;
        for (let el = active; el && el !== bar; el = el.offsetParent) {
            left += el.offsetLeft;
            top += el.offsetTop;
        }
        const place = {
            left,
            top,
            right: bar.clientWidth - left - active.offsetWidth,
            bottom: bar.clientHeight - top - active.offsetHeight
        };
        const before = state.place;
        if (before && ['left', 'top', 'right', 'bottom'].every(side => before[side] === place[side])) return;

        const { pill } = state;
        const style = getComputedStyle(active);
        pill.style.borderRadius = style.borderRadius;
        pill.classList.toggle('no-motion', !animate || !before);
        pill.classList.toggle('to-start', !!before && (place.left < before.left || place.top < before.top));
        if (!animate || !before) pill.getBoundingClientRect();
        for (const side of ['left', 'top', 'right', 'bottom']) pill.style[side] = `${place[side]}px`;
        pill.style.opacity = '1';
        state.place = place;
        lastPlace.set(state.key, { place, time: performance.now() });
    }

    function attachPill(bar, tabs, key) {
        const pill = document.createElement('span');
        pill.className = 'tab-pill no-motion';
        pill.setAttribute('aria-hidden', 'true');
        bar.classList.add('has-tab-pill');
        bar.prepend(pill);

        const state = { pill, tabs, key, place: null };
        bars.set(bar, state);
        const previous = lastPlace.get(key);
        if (previous && performance.now() - previous.time < REUSE_PLACE_MS) {
            for (const side of ['left', 'top', 'right', 'bottom']) pill.style[side] = `${previous.place[side]}px`;
            pill.getBoundingClientRect();
            state.place = previous.place;
        }
        placePill(bar);

        state.classes = new MutationObserver(() => placePill(bar));
        state.classes.observe(bar, { subtree: true, attributes: true, attributeFilter: ['class'], childList: true });
        // Fenstergröße, Schrift geladen oder Seite eingeblendet: ohne Bewegung nachrücken
        state.size = new ResizeObserver(() => placePill(bar, { animate: false }));
        state.size.observe(bar);
    }

    function updateBars() {
        for (const [bar, state] of bars) {
            if (bar.isConnected) continue;
            state.classes.disconnect();
            state.size.disconnect();
            bars.delete(bar);
        }
        for (const [selector, tabs] of TAB_BARS) {
            document.querySelectorAll(selector).forEach((bar, index) => {
                if (!bars.has(bar)) attachPill(bar, tabs, `${selector}#${index}`);
            });
        }
    }

    // ── Schalter ─────────────────────────────────────────────────────────────
    // Gedrückt wird der Knopf breiter (CSS), beim Umlegen streckt er sich, staucht sich am Rand
    // und federt zurück.
    const TOGGLES = '.switch, .lion-toggle';
    const TOGGLE_MS = 420;

    function squashToggle(input) {
        const track = input.nextElementSibling;
        if (!track || reduced.matches) return;
        const knob = getComputedStyle(track, '::before');
        const size = parseFloat(knob.height);
        const travel = track.clientWidth - size - 2 * parseFloat(knob.left);
        const [from, to] = input.checked ? [0, travel] : [travel, 0];
        const at = (progress, scaleX, scaleY, offset) => {
            // Skaliert wird um die Mitte; am Ziel soll der Knopf den Rand weiter berühren
            const push = progress === 1 ? Math.sign(to - from) * size * (1 - scaleX) / 2 : 0;
            return { transform: `translateX(${from + (to - from) * progress + push}px) scale(${scaleX}, ${scaleY})`, offset };
        };
        track.animate(
            [at(0, 1, 1, 0), at(0.5, 1.4, 0.8, 0.28), at(1, 0.78, 1.1, 0.55), at(1, 1.07, 0.96, 0.78), at(1, 1, 1, 1)],
            { duration: TOGGLE_MS, easing: 'ease-out', pseudoElement: '::before' }
        );
    }

    document.addEventListener('change', event => {
        if (event.target.matches?.('input[type="checkbox"]') && event.target.closest(TOGGLES)) squashToggle(event.target);
    });

    /** Wartet, bis der Schalter umgelegt ist – für Listen, die sich danach neu aufbauen. */
    const toggleSettled = () => new Promise(resolve => setTimeout(resolve, reduced.matches ? 0 : TOGGLE_MS));

    // ── Halten zum Bestätigen ────────────────────────────────────────────────
    // <button data-hold="900" onclick="…">: Erst wenn der Knopf so lange gehalten wurde, kommt der
    // Klick an. Losgelassen läuft die Füllung zurück.
    const HOLD_DEFAULT_MS = 650;
    const RELEASE_SPEED = 2.6;
    let held = null;
    let confirming = false;

    const holdTime = button => Number(button.dataset.hold) || HOLD_DEFAULT_MS;

    function startHold(button) {
        if (button.disabled || held) return;
        hideHint();
        let fill = button.holdFill;
        if (!fill) {
            fill = button.animate(
                [{ transform: 'scaleX(0)' }, { transform: 'scaleX(1)' }],
                { duration: holdTime(button), pseudoElement: '::after', fill: 'both', easing: 'linear' }
            );
            button.holdFill = fill;
            fill.onfinish = () => {
                const done = fill.playbackRate > 0;
                if (done) confirmHold(button);
                resetHold(button);
            };
        }
        fill.playbackRate = 1;
        fill.play();
        button.classList.add('holding', 'hold-active');
        held = { button, since: performance.now() };
    }

    function resetHold(button) {
        button.holdFill?.cancel();
        button.holdFill = null;
        button.classList.remove('holding', 'hold-active');
        if (held?.button === button) held = null;
    }

    function releaseHold() {
        if (!held) return;
        const { button, since } = held;
        held = null;
        button.classList.remove('holding');
        if (performance.now() - since < 250) showHint(button);
        if (!button.holdFill) return;
        button.holdFill.playbackRate = -RELEASE_SPEED;
        button.holdFill.play();
    }

    function confirmHold(button) {
        confirming = true;
        try {
            button.click();
        } finally {
            confirming = false;
        }
    }

    const holdButton = event => event.target.closest?.('[data-hold]');

    document.addEventListener('pointerdown', event => {
        const button = holdButton(event);
        if (button && event.button === 0) startHold(button);
    }, true);
    document.addEventListener('pointerup', releaseHold, true);
    document.addEventListener('pointercancel', releaseHold, true);
    document.addEventListener('pointermove', event => {
        if (held && event.pointerType && !held.button.contains(document.elementFromPoint(event.clientX, event.clientY))) releaseHold();
    }, true);
    window.addEventListener('blur', releaseHold);
    document.addEventListener('keydown', event => {
        const button = holdButton(event);
        if (!button || (event.key !== 'Enter' && event.key !== ' ')) return;
        event.preventDefault();
        if (!event.repeat) startHold(button);
    }, true);
    document.addEventListener('keyup', event => {
        if (event.key === 'Enter' || event.key === ' ') releaseHold();
    }, true);
    document.addEventListener('click', event => {
        if (confirming || !holdButton(event)) return;
        event.preventDefault();
        event.stopImmediatePropagation();
    }, true);

    // Kurz angetippt: erklären, was zu tun ist
    let hint = null;
    let hintTimer = null;

    function showHint(button) {
        hideHint();
        const rect = button.getBoundingClientRect();
        if (!rect.width) return;
        hint = document.createElement('div');
        hint.className = 'hold-hint';
        hint.setAttribute('role', 'status');
        hint.textContent = typeof t === 'function' ? t('hold_to_confirm') : 'Hold to confirm';
        document.body.appendChild(hint);
        const width = hint.offsetWidth;
        const center = rect.left + rect.width / 2;
        const left = Math.min(Math.max(8, center - width / 2), window.innerWidth - width - 8);
        const above = rect.top > hint.offsetHeight + 16;
        hint.style.left = `${left}px`;
        hint.style.top = `${above ? rect.top - hint.offsetHeight - 8 : rect.bottom + 8}px`;
        hint.style.transformOrigin = `${center - left}px ${above ? '100%' : '0%'}`;
        hintTimer = setTimeout(hideHint, 1600);
    }

    function hideHint() {
        clearTimeout(hintTimer);
        if (!hint) return;
        const old = hint;
        hint = null;
        old.classList.add('leaving');
        setTimeout(() => old.remove(), 160);
    }

    // ── Menüs ────────────────────────────────────────────────────────────────
    // Ein Menü wächst aus dem Knopf heraus, der es geöffnet hat, und zieht sich dorthin zurück.
    let menu = null;

    /** Einträge: { label, icon, onSelect, danger, hold }. Erneuter Aufruf am selben Anker schließt. */
    function openMenu(anchor, entries) {
        const reopened = menu?.anchor === anchor;
        closeMenu();
        if (reopened) return;

        const element = document.createElement('div');
        element.className = 'pop-menu';
        element.setAttribute('role', 'menu');
        for (const entry of entries) {
            const item = document.createElement('button');
            item.type = 'button';
            item.className = `pop-menu-item${entry.danger ? ' danger' : ''}`;
            item.setAttribute('role', 'menuitem');
            if (entry.hold) item.dataset.hold = entry.hold;
            const icon = document.createElement('i');
            icon.className = `bi ${entry.icon}`;
            const label = document.createElement('span');
            label.textContent = entry.label;
            item.append(icon, label);
            item.addEventListener('click', () => {
                closeMenu();
                entry.onSelect();
            });
            element.appendChild(item);
        }
        document.body.appendChild(element);

        const rect = anchor.getBoundingClientRect();
        const { offsetWidth: width, offsetHeight: height } = element;
        const gap = 6;
        const below = rect.bottom + gap + height <= window.innerHeight - 8;
        const alignRight = rect.right - width >= 8;
        const left = alignRight ? rect.right - width : rect.left;
        const top = below ? rect.bottom + gap : Math.max(8, rect.top - gap - height);
        element.style.left = `${left}px`;
        element.style.top = `${top}px`;
        element.style.transformOrigin = `${rect.left + rect.width / 2 - left}px ${below ? -gap : height + gap}px`;

        menu = { element, anchor, focusBefore: document.activeElement };
        anchor.setAttribute('aria-expanded', 'true');
        element.querySelector('.pop-menu-item')?.focus({ preventScroll: true });
    }

    function closeMenu() {
        if (!menu) return;
        const { element, anchor, focusBefore } = menu;
        menu = null;
        anchor.removeAttribute('aria-expanded');
        if (element.contains(document.activeElement)) focusBefore?.focus?.({ preventScroll: true });
        element.classList.add('leaving');
        setTimeout(() => element.remove(), 160);
    }

    document.addEventListener('pointerdown', event => {
        if (menu && !menu.element.contains(event.target) && !menu.anchor.contains(event.target)) closeMenu();
    }, true);
    document.addEventListener('keydown', event => {
        if (!menu) return;
        const items = [...menu.element.querySelectorAll('.pop-menu-item')];
        const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
        if (event.key === 'Escape' || event.key === 'Tab') {
            event.stopPropagation();
            closeMenu();
        } else if (step) {
            const next = (items.indexOf(document.activeElement) + step + items.length) % items.length;
            items[next].focus();
        } else {
            return;
        }
        event.preventDefault();
    }, true);
    window.addEventListener('resize', closeMenu);
    window.addEventListener('blur', closeMenu);
    document.addEventListener('scroll', event => {
        if (menu && !menu.element.contains(event.target)) closeMenu();
    }, true);

    // ── Fenster (Modals) ─────────────────────────────────────────────────────
    // Die Fenster werden an vielen Stellen in den body gehängt und mit remove() entfernt. Beim
    // Entfernen bleibt kurz eine Kopie stehen, die ausblendet.
    const MODAL_LEAVE_MS = 180;

    const isModal = node => node.nodeType === 1 && node.parentNode !== null
        ? node.style?.position === 'fixed' && getComputedStyle(node).display === 'flex' && node.offsetWidth >= window.innerWidth
        : false;

    function leaveModal(node) {
        const ghost = node.cloneNode(true);
        ghost.removeAttribute('id');
        ghost.querySelectorAll('[id]').forEach(el => el.removeAttribute('id'));
        ghost.classList.remove('modal-enter');
        ghost.classList.add('modal-leave');
        ghost.setAttribute('aria-hidden', 'true');
        ghost.inert = true;
        document.body.appendChild(ghost);
        setTimeout(() => ghost.remove(), MODAL_LEAVE_MS);
    }

    const knownModals = new WeakSet();
    function updateModals(records) {
        const added = records.flatMap(r => [...r.addedNodes]).filter(node => !node.classList?.contains('modal-leave') && isModal(node));
        const removed = records.flatMap(r => [...r.removedNodes]).filter(node => knownModals.has(node) && !node.isConnected);
        added.forEach(node => {
            knownModals.add(node);
            // Neu aufgebautes Fenster (gleiche id): kein Ein- und Ausblenden
            if (!removed.length) node.classList.add('modal-enter');
        });
        if (!added.length && !reduced.matches) removed.forEach(leaveModal);
    }

    // ── Ansichten ────────────────────────────────────────────────────────────

    /** Neuer Inhalt kommt kurz von unten herein. */
    function enter(element) {
        if (!element || reduced.matches) return;
        element.animate(
            [{ opacity: 0, transform: 'translateY(6px)' }, { opacity: 1, transform: 'none' }],
            { duration: 260, easing: EASE }
        );
    }

    // ── Kein Webseiten-Verhalten ─────────────────────────────────────────────
    // Bilder und Links lassen sich nicht aus dem Fenster ziehen. Dateien hineinziehen geht weiter.
    document.addEventListener('dragstart', event => {
        if (!event.target.closest?.('[draggable="true"]')) event.preventDefault();
    }, true);

    let scheduled = false;
    new MutationObserver(() => {
        if (scheduled) return;
        scheduled = true;
        requestAnimationFrame(() => {
            scheduled = false;
            updateBars();
        });
    }).observe(document.documentElement, { childList: true, subtree: true });
    document.addEventListener('DOMContentLoaded', () => {
        updateBars();
        new MutationObserver(updateModals).observe(document.body, { childList: true });
    });

    return { openMenu, closeMenu, enter, toggleSettled };
})();
