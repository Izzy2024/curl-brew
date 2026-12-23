import { createRoot } from "@zenbu-labs/pixel";
import { createDemoClient } from "./core/demo";
import { createEngineClient } from "./core/engine";
import { App } from "./ui/app";
import { Store } from "./ui/store";

const args = process.argv.slice(2);
const demoLinux = args.includes("--demo-linux");
const demo = args.includes("--demo") || demoLinux;
const dryRun = args.includes("--dry-run");
const backend = demo
    ? createDemoClient(demoLinux ? { platform: "linux", requireSudoAuth: true } : {})
    : createEngineClient();
const store = new Store({ backend, demo, dryRun });

const quit = () => {
    store.stop();
    root.stop();
};

/** Keys while the manager list on the left has focus. */
function sidebarKey(key: string): boolean {
    switch (key) {
        case "up":
        case "k":
            return store.moveSection(-1), true;
        case "down":
        case "j":
            return store.moveSection(1), true;
        case "right":
        case "enter":
        case "tab":
            return store.setPane("list"), true;
        case "u":
            return store.upgrade(), true;
        case "i":
            return store.openInstall(), true;
        case "d":
        case "backspace":
        case "delete":
            return store.uninstall(), true;
    }
    return false;
}

/** Keys while the list on the right has focus. */
function listKey(key: string, text: string | undefined): boolean {
    if (key === "space" || key === " " || text === " ") return store.toggleSelect(), true;
    switch (key) {
        case "up":
        case "k":
            return store.moveRow(-1), true;
        case "down":
        case "j":
            return store.moveRow(1), true;
        case "pageup":
            return store.moveRow(-10), true;
        case "pagedown":
            return store.moveRow(10), true;
        case "home":
            return store.moveRow(-Infinity), true;
        case "end":
            return store.moveRow(Infinity), true;
        case "left":
        case "h":
        case "escape":
            return store.back(), true;
        case "tab":
            return store.setPane("sidebar"), true;
        case "/":
            return store.startFilter(), true;
        case "f":
            return store.toggleUpdatesOnly(), true;
        case "s":
            return store.cycleSort(), true;
        case "t":
            return store.cycleKindFilter(), true;
        case "m":
            return store.toggleSelect(), true;
        case "u":
            return store.upgrade(), true;
        case "i":
            return store.openInstall(), true;
        case "d":
        case "backspace":
        case "delete":
            return store.uninstall(), true;
        case "c":
            return void store.copyCommand(), true;
        case "o":
            return store.openLink(), true;
    }
    return false;
}

/** Keys while the inline filter input is active. */
function filterKey(key: string, text: string | undefined): boolean {
    const { filter } = store.get();
    switch (key) {
        case "escape":
            return store.cancelFilter(), true;
        case "enter":
            return store.commitFilter(), true;
        case "backspace":
        case "delete":
            return store.typeFilter(filter.slice(0, -1)), true;
    }
    if (text && text.length > 0) {
        store.typeFilter(filter + text);
        return true;
    }
    return false;
}

/** Keys while the remote install overlay is active. */
function installKey(key: string, text: string | undefined): boolean {
    const modal = store.get().installModal;
    if (!modal) return false;
    switch (key) {
        case "escape":
            return store.closeInstall(), true;
        case "enter":
            return void store.installEnter(), true;
        case "up":
            return store.moveInstallRow(-1), true;
        case "down":
            return store.moveInstallRow(1), true;
        case "backspace":
        case "delete":
            return store.typeInstallQuery(modal.query.slice(0, -1)), true;
    }
    if (text && text.length > 0) {
        store.typeInstallQuery(modal.query + text);
        return true;
    }
    return false;
}

/** Keys while the masked sudo password overlay is active. */
function passwordKey(
    key: string,
    text: string | undefined,
    mods: { ctrl: boolean; alt: boolean; super: boolean; shift: boolean },
): boolean {
    const modal = store.get().passwordModal;
    if (!modal) return false;
    if (key === "escape") return store.cancelPassword(), true;
    if (modal.busy) return true;
    if (mods.ctrl || mods.super) return true;
    switch (key) {
        case "enter":
            return void store.submitPassword(), true;
        case "backspace":
        case "delete":
            return store.typePassword(modal.value.slice(0, -1)), true;
        case "space":
            if (!text) return store.typePassword(modal.value + " "), true;
            break;
    }
    if (text && text.length > 0 && !/[\r\n\t\x00-\x1f\x7f]/.test(text)) {
        store.typePassword(modal.value + text);
    }
    return true;
}

const root = createRoot({
    name: "curlbrew",
    onKey(event) {
        if (event.kind === "release") return;
        const { key, mods, text } = event;
        if (mods.ctrl && key === "c") return quit(), true;
        const state = store.get();
        if (state.passwordModal) return passwordKey(key, text, mods);
        if (mods.ctrl || mods.alt || mods.super) return;
        if (state.filterMode) return filterKey(key, text);
        if (state.installModal) return installKey(key, text);
        const isUpperM = key === "M" || text === "M" || (key === "m" && mods.shift);
        if (isUpperM && state.selectedIds.length > 0) return store.clearSelection(), true;
        const isUpperU = key === "U" || text === "U" || (key === "u" && mods.shift);
        // When batch "Actualizar todo" is armed, Enter / U / a / u confirm the batch
        // (so releasing Shift or pressing Enter never falls back to a single package).
        if (state.confirm && state.confirm.key.startsWith("U:")) {
            if (key === "escape") return store.clearConfirm(), true;
            if (key === "enter" || isUpperU || key === "a" || key === "u") return store.confirmArmed(), true;
            if (key === "c" && !mods.shift) return void store.copyCommand(), true;
        }
        if (key === "q") return quit(), true;
        if (key === "r") return store.rescan(), true;
        if (key === "v") return void store.checkCliVersion(), true;
        if (isUpperU || key === "a") return store.upgradeAll(), true;
        if (key === "L" || text === "L" || (key === "l" && mods.shift)) return store.copyLog(), true;
        if (key === "l") return store.toggleLog(), true;
        if (key === "C" || text === "C" || (key === "c" && mods.shift)) return store.clearLogs(), true;
        if (key === "e") return store.copyError(), true;
        if (key === "x") return store.cancelRunning(), true;
        if (key === "+" || key === "=") return store.adjustZoom(0.08), true;
        if (key === "-" || key === "_") return store.adjustZoom(-0.08), true;
        if (key === "0") return store.resetZoom(), true;
        const handled = state.pane === "sidebar" ? sidebarKey(key) : listKey(key, text);
        return handled || undefined;
    },
    onResize() {
        render();
    },
});

function render() {
    root.render(<App root={root} store={store} />);
}

root.setTitle("Curlbrew");
render();
store.rescan();
