"use strict";

/**
 * Unit and smoke tests for the CLI core (Lane B).
 *
 * Runs against the compiled output (`dist/`), so build first:
 *   npm run build && npm test
 */

const assert = require("node:assert/strict");
const path = require("node:path");
const { spawnSync } = require("node:child_process");
const { test, describe } = require("node:test");

const ROOT = path.resolve(__dirname, "..");
const dist = (...parts) => path.join(ROOT, "dist", ...parts);

const { compareVersions, cleanName, kindLabel, plural, tilde, truncate } = require(dist("core", "format.js"));
const { arrangePackages, availableKinds, nextKindFilter, nextSort } = require(dist("core", "ordering.js"));
const { createDemoClient } = require(dist("core", "demo.js"));
const { emptyScanSnapshot, indexUpgrades } = require(dist("core", "types.js"));
const {
  SECTIONS,
  SECTION,
  PROVIDER_IDS,
  activeProviderIds,
  defaultProviderIds,
  visibleSections,
} = require(dist("core", "categories.js"));
const { findEngineBinary, MISSING_ENGINE_MESSAGE } = require(dist("core", "engine.js"));

/** The macOS demo catalog, pinned so the suite does not depend on the host OS. */
const MAC = { platform: "darwin" };
const LINUX = { platform: "linux" };

function demoClient(options = MAC) {
  return createDemoClient(options);
}

/**
 * Loads the TUI store without Pixel's root module, which needs Electron.
 * Only the clipboard boundary is replaced; the Store stays real.
 */
function loadStoreModule() {
  const Module = require("node:module");
  const originalLoad = Module._load;
  Module._load = function (request, parent, isMain) {
    if (request === "@zenbu-labs/pixel") return { setClipboard: () => undefined };
    return originalLoad.call(this, request, parent, isMain);
  };
  try {
    return require(dist("ui", "store.js"));
  } finally {
    Module._load = originalLoad;
  }
}

function runBin(args, env = {}) {
  return spawnSync(process.execPath, [path.join(ROOT, "bin", "curlbrew.cjs"), ...args], {
    cwd: ROOT,
    encoding: "utf8",
    env: { ...process.env, ...env },
    timeout: 60_000,
  });
}

function pkg(provider, kind, name, version, summary = "", location = null) {
  return {
    id: `${provider}\t${kind}\t${name}`,
    name,
    version,
    provider,
    kind,
    summary,
    location,
  };
}

function scanOnce(client) {
  const events = [];
  return new Promise((resolve, reject) => {
    const handle = client.scan((event) => events.push(event));
    handle.done.then(() => resolve(events)).catch(reject);
  });
}

function collectEvents(client, action, expected, dryRun) {
  const events = [];
  const handle = client.execute(action, expected, dryRun, (event) => events.push(event));
  return handle.done.then((result) => ({ result, events }));
}

async function waitFor(predicate, message, timeout = 10_000) {
  const deadline = Date.now() + timeout;
  while (!predicate()) {
    if (Date.now() >= deadline) assert.fail(message);
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
}

describe("format", () => {
  test("compareVersions compares numeric chunks, not text", () => {
    assert.ok(compareVersions("1.10.0", "1.9.2") > 0);
    assert.ok(compareVersions("1.9.2", "1.10.0") < 0);
    assert.equal(compareVersions("1.2.3", "1.2.3"), 0);
    assert.ok(compareVersions("2.0.0", "2.0.0-beta") < 0, "more chunks wins");
    assert.ok(compareVersions("1.0.0-beta", "1.0.0-alpha") > 0);
    assert.ok(compareVersions("10.0.0", "9.0.0") > 0);
    assert.ok(compareVersions("1.0.0-2", "1.0.0-10") < 0);
  });

  test("tilde, truncate, kindLabel, plural and cleanName", () => {
    const home = "/Users/someone";
    assert.equal(tilde(`${home}/.bun/bin/bun`, home), "~/.bun/bin/bun");
    assert.equal(tilde(home, home), "~");
    assert.equal(tilde("/opt/homebrew/bin/brew", home), "/opt/homebrew/bin/brew");
    assert.equal(truncate("hello world", 20), "hello world");
    assert.equal(truncate("hello world", 8), "hello w…");
    assert.equal(truncate("abc", 0), "");
    assert.equal(kindLabel("globalPackage"), "global");
    assert.equal(kindLabel("formula"), "formula");
    assert.equal(plural(1, "package"), "1 package");
    assert.equal(plural(3, "package"), "3 packages");
    assert.equal(plural(10, "formula", "formulae"), "10 formulae");
    assert.equal(cleanName("  a\u0000b\n c  "), "a b c");
  });
});

describe("ordering", () => {
  const packages = [
    pkg("homebrew", "formula", "jq", "1.7.1", "JSON processor"),
    pkg("homebrew", "formula", "bat", "0.24.0", "cat clone"),
    pkg("homebrew", "cask", "ghostty", "1.0.1", "Terminal"),
    pkg("npm", "globalPackage", "typescript", "5.7.2", "TypeScript compiler"),
  ];
  const upgrades = indexUpgrades([
    {
      id: packages[0].id,
      name: "jq",
      provider: "homebrew",
      kind: "formula",
      installed_version: "1.7.1",
      available_version: "1.8.0",
      pinned: false,
    },
    {
      id: packages[3].id,
      name: "typescript",
      provider: "npm",
      kind: "globalPackage",
      installed_version: "5.7.2",
      available_version: "5.7.3",
      pinned: false,
    },
  ]);

  test("updatesFirst puts packages with upgrades first, then by name", () => {
    const rows = arrangePackages(packages, upgrades, {
      query: "",
      updatesOnly: false,
      kindFilter: "all",
      sort: "updatesFirst",
    });
    assert.deepEqual(
      rows.map((row) => row.name),
      ["jq", "typescript", "bat", "ghostty"]
    );
  });

  test("name is case-insensitive and version is newest first", () => {
    const byName = arrangePackages(packages, upgrades, {
      query: "",
      updatesOnly: false,
      kindFilter: "all",
      sort: "name",
    });
    assert.deepEqual(
      byName.map((row) => row.name),
      ["bat", "ghostty", "jq", "typescript"]
    );
    const byVersion = arrangePackages(packages, upgrades, {
      query: "",
      updatesOnly: false,
      kindFilter: "all",
      sort: "version",
    });
    assert.deepEqual(
      byVersion.map((row) => row.name),
      ["typescript", "jq", "ghostty", "bat"]
    );
  });

  test("query matches name and summary, case-insensitively", () => {
    const rows = arrangePackages(packages, upgrades, {
      query: "CLONE",
      updatesOnly: false,
      kindFilter: "all",
      sort: "name",
    });
    assert.deepEqual(
      rows.map((row) => row.name),
      ["bat"]
    );
    const byName = arrangePackages(packages, upgrades, {
      query: "TYPEScript",
      updatesOnly: false,
      kindFilter: "all",
      sort: "name",
    });
    assert.equal(byName.length, 1);
  });

  test("updatesOnly and kindFilter narrow the list", () => {
    const pending = arrangePackages(packages, upgrades, {
      query: "",
      updatesOnly: true,
      kindFilter: "all",
      sort: "updatesFirst",
    });
    assert.deepEqual(
      pending.map((row) => row.name),
      ["jq", "typescript"]
    );
    const casks = arrangePackages(packages, upgrades, {
      query: "",
      updatesOnly: false,
      kindFilter: "cask",
      sort: "updatesFirst",
    });
    assert.deepEqual(
      casks.map((row) => row.name),
      ["ghostty"]
    );
  });

  test("availableKinds and the sort/kind cycles", () => {
    assert.deepEqual(availableKinds(packages), ["formula", "cask", "globalPackage"]);
    assert.equal(nextSort("updatesFirst"), "name");
    assert.equal(nextSort("name"), "version");
    assert.equal(nextSort("version"), "updatesFirst");
    assert.equal(nextKindFilter("all", ["formula", "cask"]), "formula");
    assert.equal(nextKindFilter("cask", ["formula", "cask"]), "all");
  });
});

describe("categories", () => {
  test("sections are ordered and complete", () => {
    assert.deepEqual(
      SECTIONS.map((section) => section.id),
      [
        "overview",
        "apt",
        "dnf",
        "pacman",
        "flatpak",
        "homebrew",
        "npm",
        "pnpm",
        "bun",
        "cargo",
        "installers",
      ]
    );
    assert.deepEqual(SECTION.overview.color, [251, 191, 36]);
    assert.deepEqual(SECTION.cargo.color, [245, 158, 11]);
    assert.deepEqual(SECTION.installers.color, [34, 211, 238]);
    assert.deepEqual(SECTION.apt.color, [235, 87, 87]);
    assert.deepEqual(SECTION.dnf.color, [59, 130, 246]);
    assert.deepEqual(SECTION.pacman.color, [23, 147, 209]);
    assert.deepEqual(SECTION.flatpak.color, [139, 92, 246]);
    assert.deepEqual(PROVIDER_IDS, [
      "apt",
      "dnf",
      "pacman",
      "flatpak",
      "homebrew",
      "npm",
      "pnpm",
      "bun",
      "cargo",
    ]);
    for (const section of SECTIONS) {
      assert.ok(section.name.length > 0);
      assert.ok(section.blurb.length > 0);
      assert.equal(section.color.length, 3);
    }
  });

  test("emptyScanSnapshot starts idle with empty maps", () => {
    const scan = emptyScanSnapshot();
    assert.equal(scan.phase, "idle");
    assert.deepEqual(scan.packages, {});
    assert.deepEqual(scan.upgrades, {});
    assert.deepEqual(scan.installers, []);
  });
});

describe("platform sections", () => {
  test("macOS shows five managers, never apt/dnf/pacman/flatpak", () => {
    assert.deepEqual(defaultProviderIds("darwin"), ["homebrew", "npm", "pnpm", "bun", "cargo"]);

    const scanning = emptyScanSnapshot();
    assert.deepEqual(activeProviderIds(scanning, "darwin"), ["homebrew", "npm", "pnpm", "bun", "cargo"]);
    assert.deepEqual(
      visibleSections(scanning, "darwin").map((section) => section.id),
      ["overview", "homebrew", "npm", "pnpm", "bun", "cargo", "installers"]
    );

    const hello = emptyScanSnapshot();
    hello.providers = ["homebrew", "npm", "cargo"];
    assert.deepEqual(activeProviderIds(hello, "darwin"), ["homebrew", "npm", "cargo"]);
    const sections = visibleSections(hello, "darwin").map((section) => section.id);
    assert.deepEqual(sections, ["overview", "homebrew", "npm", "cargo", "installers"]);
    for (const absent of ["apt", "dnf", "pacman", "flatpak"]) {
      assert.ok(!sections.includes(absent), `${absent} has no business on a Mac`);
    }
  });

  test("Linux follows the engine's hello and falls back to the snapshots it has", () => {
    assert.deepEqual(defaultProviderIds("linux"), PROVIDER_IDS);
    assert.deepEqual(activeProviderIds(emptyScanSnapshot(), "linux"), PROVIDER_IDS);

    const hello = emptyScanSnapshot();
    hello.providers = ["npm", "apt", "flatpak", "cargo"];
    // Canonical order, no matter what order the engine reported.
    assert.deepEqual(activeProviderIds(hello, "linux"), ["apt", "flatpak", "npm", "cargo"]);
    assert.deepEqual(
      visibleSections(hello, "linux").map((section) => section.id),
      ["overview", "apt", "flatpak", "npm", "cargo", "installers"]
    );

    // No hello yet, but snapshots already arrived: those are the managers present.
    const snapshotted = emptyScanSnapshot();
    snapshotted.snapshots = {
      flatpak: {
        id: "flatpak",
        name: "Flatpak",
        status: "available",
        version: "1.14.10",
        binary: "/usr/bin/flatpak",
        expected_binary: null,
        error: null,
        package_count: 1,
        load_error: null,
      },
      npm: {
        id: "npm",
        name: "npm",
        status: "available",
        version: "10.9.0",
        binary: "/usr/bin/npm",
        expected_binary: null,
        error: null,
        package_count: 1,
        load_error: null,
      },
    };
    assert.deepEqual(activeProviderIds(snapshotted, "linux"), ["flatpak", "npm"]);

    // A hello that lists nothing unknown keeps the platform default.
    const empty = emptyScanSnapshot();
    empty.providers = [];
    assert.deepEqual(activeProviderIds(empty, "darwin"), defaultProviderIds("darwin"));
  });
});

describe("engine discovery", () => {
  test("findEngineBinary honours CURLBREW_ENGINE_BIN and never throws", () => {
    const previous = process.env.CURLBREW_ENGINE_BIN;
    process.env.CURLBREW_ENGINE_BIN = path.join(ROOT, "missing-engine");
    try {
      const found = findEngineBinary(ROOT);
      // Either null or a real binary found through PATH/target dirs; never the missing override.
      assert.notEqual(found, path.join(ROOT, "missing-engine"));
    } finally {
      if (previous === undefined) delete process.env.CURLBREW_ENGINE_BIN;
      else process.env.CURLBREW_ENGINE_BIN = previous;
    }
    assert.match(MISSING_ENGINE_MESSAGE, /curlbrew-engine binary not found/);
  });
});

describe("demo backend", () => {
  test("scan streams snapshots, packages, installers and upgrades", async () => {
    const client = demoClient();
    try {
      const events = await scanOnce(client);
      const kinds = events.map((event) => event.event);
      assert.equal(kinds[0], "hello");
      assert.deepEqual(events[0].providers, ["homebrew", "npm", "pnpm", "bun", "cargo"]);
      assert.equal(kinds[1], "scan_progress");
      assert.equal(kinds[kinds.length - 1], "scan_done");

      const snapshots = events.filter((event) => event.event === "provider_snapshot");
      assert.deepEqual(
        snapshots.map((event) => event.snapshot.id),
        ["homebrew", "npm", "pnpm", "bun", "cargo"]
      );
      for (const snapshot of snapshots) {
        assert.equal(snapshot.snapshot.status, "available");
        assert.ok(snapshot.snapshot.package_count > 0);
      }

      const packages = events.filter((event) => event.event === "packages");
      assert.equal(packages.length, 5);
      for (const frame of packages) {
        assert.ok(frame.items.length > 0);
        for (const item of frame.items) {
          assert.equal(item.id, `${item.provider}\t${item.kind}\t${item.name}`);
        }
      }

      const installers = events.find((event) => event.event === "installers");
      assert.ok(installers.items.length >= 5);
      assert.ok(installers.items.some((entry) => entry.id === "magpie" && entry.installed));
      assert.ok(installers.items.some((entry) => entry.id === "deno" && !entry.installed));

      const upgrades = events.find((event) => event.event === "upgrades");
      assert.ok(upgrades.items.length >= 6, "at least six pending updates");
      assert.ok(upgrades.items.some((row) => row.pinned), "one pinned formula");

      const done = events[events.length - 1];
      assert.equal(done.cancelled, false);
    } finally {
      client.close();
    }
  });

  test("details and search answer like the engine", async () => {
    const client = demoClient();
    try {
      const jq = pkg("homebrew", "formula", "jq", "1.7.1", "JSON");
      const details = await client.details(jq);
      assert.match(details.homepage, /jqlang/);
      assert.deepEqual(details.dependencies, ["oniguruma"]);
      assert.equal(details.location, null);

      const results = await client.search("homebrew", "fd");
      assert.ok(results.length >= 1);
      assert.ok(results.every((row) => row.provider === "homebrew"));
      assert.ok(results.some((row) => row.name === "fd"));

      const none = await client.search("npm", "zzzz-not-a-package");
      assert.deepEqual(none, []);

      await assert.rejects(() => client.search("npm", "   "), /búsqueda/);
    } finally {
      client.close();
    }
  });

  test("plans exact verbatim commands", async () => {
    const client = demoClient();
    try {
      const upgrade = await client.plan({
        kind: "upgrade",
        provider: "homebrew",
        pkg_kind: "formula",
        name: "jq",
      });
      assert.equal(upgrade.commands.length, 1);
      assert.equal(upgrade.commands[0].display, "/opt/homebrew/bin/brew upgrade --formula -- jq");
      assert.deepEqual(upgrade.commands[0].argv, [
        "/opt/homebrew/bin/brew",
        "upgrade",
        "--formula",
        "--",
        "jq",
      ]);

      const cask = await client.plan({
        kind: "uninstall",
        provider: "homebrew",
        pkg_kind: "cask",
        name: "ghostty",
      });
      assert.match(cask.commands[0].display, /uninstall --cask -- ghostty$/);

      const npm = await client.plan({
        kind: "upgrade",
        provider: "npm",
        pkg_kind: "globalPackage",
        name: "typescript",
      });
      assert.match(npm.commands[0].display, /npm install --global -- typescript@latest$/);

      const pnpm = await client.plan({
        kind: "upgrade",
        provider: "pnpm",
        pkg_kind: "globalPackage",
        name: "turbo",
      });
      assert.match(pnpm.commands[0].display, /pnpm update --global -- turbo$/);

      const bun = await client.plan({
        kind: "upgrade",
        provider: "bun",
        pkg_kind: "globalPackage",
        name: "wrangler",
      });
      assert.match(bun.commands[0].display, /bun update --global -- wrangler$/);

      const cargo = await client.plan({
        kind: "upgrade",
        provider: "cargo",
        pkg_kind: "tool",
        name: "ripgrep",
      });
      assert.match(cargo.commands[0].display, /~\/\.cargo\/bin\/cargo install --locked -- ripgrep$/);
      assert.match(cargo.warning ?? "", /No hay una versión más nueva/);

      const cargoInstall = await client.plan({
        kind: "install",
        provider: "cargo",
        pkg_kind: "tool",
        name: "fd-find",
      });
      assert.equal(cargoInstall.commands[0].display, "~/.cargo/bin/cargo install --locked -- fd-find");

      const cargoUninstall = await client.plan({
        kind: "uninstall",
        provider: "cargo",
        pkg_kind: "tool",
        name: "bat",
      });
      assert.equal(cargoUninstall.commands[0].display, "~/.cargo/bin/cargo uninstall -- bat");

      const all = await client.plan({ kind: "upgrade_all", provider: null });
      assert.ok(all.commands.length >= 3);
      assert.match(all.title, /^Actualizar todo \(\d+ paquetes\)$/);
      assert.match(all.warning ?? "", /continúa con el siguiente/);
      assert.ok(all.commands.every((entry) => entry.argv.length > 0));
      assert.ok(all.commands.every((entry) => !entry.display.includes("libpq")), "pinned stays out");
      assert.deepEqual(
        all.commands.map((entry) => entry.display).sort(),
        [
          "/opt/homebrew/bin/brew upgrade --cask -- ghostty",
          "/opt/homebrew/bin/brew upgrade --formula -- jq",
          "/opt/homebrew/bin/brew upgrade --formula -- neovim",
          "/opt/homebrew/bin/npm install --global -- typescript@latest",
          "~/.bun/bin/bun update --global -- wrangler",
          "~/.local/share/pnpm/pnpm update --global -- turbo",
        ].sort()
      );
      assert.equal(all.commands.length, 6);

      const install = await client.plan({
        kind: "install",
        provider: "homebrew",
        pkg_kind: "formula",
        name: "zellij",
      });
      assert.match(install.commands[0].display, /brew install --formula -- zellij$/);

      const tool = await client.plan({ kind: "curl_install", installer_id: "deno" });
      assert.equal(
        tool.commands[0].display,
        '/bin/zsh -lc "curl -fsSL https://deno.land/install.sh | sh"'
      );

      const uninstallTool = await client.plan({ kind: "curl_uninstall", installer_id: "magpie" });
      assert.match(uninstallTool.commands[0].display, /--uninstall/);

      await assert.rejects(
        () =>
          client.plan({
            kind: "upgrade",
            provider: "homebrew",
            pkg_kind: "formula",
            name: "--force",
          }),
        /no es válido/
      );
      await assert.rejects(() => client.plan({ kind: "curl_uninstall", installer_id: "homebrew" }), /desinstalador/);
    } finally {
      client.close();
    }
  });

  test("execute refuses a plan that does not match expected_commands", async () => {
    const client = demoClient();
    try {
      const action = { kind: "upgrade", provider: "homebrew", pkg_kind: "formula", name: "jq" };
      const mismatch = await collectEvents(client, action, ["rm -rf /"], true);
      assert.equal(mismatch.result.succeeded, false);
      assert.equal(mismatch.result.cancelled, false);
      assert.ok(mismatch.events.some((event) => event.event === "error"));

      const empty = await collectEvents(client, action, [], true);
      assert.equal(empty.result.succeeded, false);

      // A refused execute must not have changed anything.
      const plan = await client.plan(action);
      assert.equal(plan.commands[0].display, "/opt/homebrew/bin/brew upgrade --formula -- jq");
    } finally {
      client.close();
    }
  });

  test("dry run reports every step and changes nothing", async () => {
    const client = demoClient();
    try {
      const action = { kind: "upgrade", provider: "homebrew", pkg_kind: "formula", name: "jq" };
      const plan = await client.plan(action);
      const expected = plan.commands.map((entry) => entry.display);
      const { result, events } = await collectEvents(client, action, expected, true);

      assert.deepEqual(result, { succeeded: true, cancelled: false, summary: "1/1 completados" });
      assert.ok(events.some((event) => event.event === "op_started"));
      assert.ok(events.some((event) => event.event === "op_stdout" && /dry-run/.test(event.text)));
      assert.ok(events.some((event) => event.event === "op_step_done" && event.exit_code === 0));
      assert.ok(events.some((event) => event.event === "op_finished" && event.succeeded));

      const after = await client.plan(action);
      assert.ok(after.commands.length === 1, "still pending after a dry run");
    } finally {
      client.close();
    }
  });

  test("a real upgrade streams progress and marks the update done", async () => {
    const client = demoClient();
    try {
      const action = { kind: "upgrade", provider: "homebrew", pkg_kind: "formula", name: "jq" };
      const plan = await client.plan(action);
      const expected = plan.commands.map((entry) => entry.display);
      const { result, events } = await collectEvents(client, action, expected, false);

      assert.equal(result.succeeded, true);
      assert.equal(result.cancelled, false);
      assert.equal(result.summary, "1/1 completados");
      const progress = events.filter((event) => event.event === "op_progress");
      assert.ok(progress.length >= 5, "several progress frames");
      const last = progress[progress.length - 1].progress;
      assert.equal(last.is_finished, true);
      assert.equal(last.fraction, 1);
      assert.match(last.cli_bar_line, /100%/);

      // The pending upgrade is gone and the version moved.
      const rescan = await scanOnce(client);
      const upgrades = rescan.find((event) => event.event === "upgrades");
      assert.ok(!upgrades.items.some((row) => row.name === "jq"));
      const packages = rescan.find((event) => event.event === "packages");
      const jq = packages.items.find((item) => item.name === "jq");
      assert.equal(jq.version, "1.8.0");
    } finally {
      client.close();
    }
  });

  test("cancel stops a running execute without applying it", async () => {
    const client = demoClient();
    try {
      const action = { kind: "uninstall", provider: "npm", pkg_kind: "globalPackage", name: "eslint" };
      const plan = await client.plan(action);
      const expected = plan.commands.map((entry) => entry.display);
      const events = [];
      const handle = client.execute(action, expected, false, (event) => events.push(event));
      await new Promise((resolve) => setTimeout(resolve, 80));
      handle.cancel();
      const result = await handle.done;

      assert.equal(result.cancelled, true);
      assert.equal(result.succeeded, false);
      assert.ok(events.some((event) => event.event === "op_finished" && event.cancelled));
      assert.ok(!events.some((event) => event.event === "op_step_done" && event.succeeded));

      // eslint is still installed: a cancelled run does not mutate the catalog.
      const rescan = await scanOnce(client);
      const packages = rescan.find((event) => event.event === "packages" && event.provider === "npm");
      assert.ok(packages.items.some((item) => item.name === "eslint"));
    } finally {
      client.close();
    }
  });

  test("scan can be cancelled", async () => {
    const client = demoClient();
    try {
      const events = [];
      const handle = client.scan((event) => events.push(event));
      setTimeout(() => handle.cancel(), 40);
      await handle.done;
      const last = events[events.length - 1];
      assert.equal(last.event, "scan_done");
      assert.equal(last.cancelled, true);
    } finally {
      client.close();
    }
  });
});

describe("linux demo catalog", () => {
  test("announces and scans an apt + Flatpak Linux machine", async () => {
    const client = demoClient(LINUX);
    try {
      const events = await scanOnce(client);
      assert.equal(events[0].event, "hello");
      assert.deepEqual(events[0].providers, ["apt", "flatpak", "npm", "cargo"]);

      const snapshots = events.filter((event) => event.event === "provider_snapshot");
      assert.deepEqual(
        snapshots.map((event) => event.snapshot.id),
        ["apt", "flatpak", "npm", "cargo"]
      );
      for (const snapshot of snapshots) {
        assert.equal(snapshot.snapshot.status, "available");
        assert.ok(snapshot.snapshot.package_count > 0);
      }

      const packages = events.filter((event) => event.event === "packages");
      assert.equal(packages.length, 4);
      const apt = packages.find((frame) => frame.provider === "apt");
      assert.ok(apt.items.length >= 10);
      assert.ok(apt.items.every((item) => item.kind === "systemPackage"));
      const flatpak = packages.find((frame) => frame.provider === "flatpak");
      assert.ok(flatpak.items.some((item) => item.name === "org.mozilla.firefox"));
      assert.ok(flatpak.items.some((item) => item.name === "com.visualstudio.code"));
      assert.ok(flatpak.items.every((item) => item.kind === "flatpak"));
      assert.ok(!packages.some((frame) => frame.provider === "homebrew"), "no brew on this box");
      assert.ok(!packages.some((frame) => frame.provider === "pnpm"));

      const upgrades = events.find((event) => event.event === "upgrades").items;
      const aptUpdates = upgrades.filter((row) => row.provider === "apt");
      assert.ok(aptUpdates.length >= 1 && aptUpdates.length <= 2, "apt has one or two updates");
      assert.ok(upgrades.some((row) => row.provider === "flatpak"));
    } finally {
      client.close();
    }
  });

  test("plans the Linux commands without any shell pipeline", async () => {
    const client = demoClient(LINUX);
    try {
      const single = await client.plan({
        kind: "upgrade",
        provider: "apt",
        pkg_kind: "systemPackage",
        name: "curl",
      });
      assert.equal(single.commands[0].display, "sudo -n apt install -y --only-upgrade -- curl");
      assert.deepEqual(single.commands[0].argv.slice(0, 4), ["sudo", "-n", "apt", "install"]);

      const flatpak = await client.plan({
        kind: "upgrade",
        provider: "flatpak",
        pkg_kind: "flatpak",
        name: "org.mozilla.firefox",
      });
      assert.equal(flatpak.commands[0].display, "/usr/bin/flatpak update -y org.mozilla.firefox");

      const remove = await client.plan({
        kind: "uninstall",
        provider: "apt",
        pkg_kind: "systemPackage",
        name: "vim",
      });
      assert.equal(remove.commands[0].display, "sudo -n apt remove -y -- vim");

      const install = await client.plan({
        kind: "install",
        provider: "flatpak",
        pkg_kind: "flatpak",
        name: "org.videolan.VLC",
      });
      assert.equal(
        install.commands[0].display,
        "/usr/bin/flatpak install --user -y flathub org.videolan.VLC"
      );

      // "Update all" keeps one command per manager-wide upgrade.
      const all = await client.plan({ kind: "upgrade_all", provider: null });
      const displays = all.commands.map((entry) => entry.display);
      assert.ok(displays.includes("sudo -n apt upgrade -y"), displays.join(", "));
      assert.ok(displays.includes("/usr/bin/flatpak update -y"));
      assert.ok(displays.includes("/usr/bin/npm install --global -- typescript@latest"));
      assert.ok(displays.every((display) => !display.includes("|")));

      const search = await client.search("flatpak", "vlc");
      assert.ok(search.some((row) => row.name === "org.videolan.VLC"));
    } finally {
      client.close();
    }
  });

  test("execute re-plans and applies an apt upgrade exactly once", async () => {
    const client = demoClient(LINUX);
    try {
      const action = { kind: "upgrade", provider: "apt", pkg_kind: "systemPackage", name: "git" };
      const plan = await client.plan(action);
      const expected = plan.commands.map((entry) => entry.display);
      const { result } = await collectEvents(client, action, expected, false);
      assert.equal(result.succeeded, true);

      const rescan = await scanOnce(client);
      const upgrades = rescan.find((event) => event.event === "upgrades").items;
      assert.ok(!upgrades.some((row) => row.name === "git"));
      const packages = rescan.find(
        (event) => event.event === "packages" && event.provider === "apt"
      );
      assert.equal(packages.items.find((item) => item.name === "git").version, "2.45.2");
    } finally {
      client.close();
    }
  });

  test("curlbrew.cjs --export --demo-linux emits apt and Flatpak reinstall commands", () => {
    const result = runBin(["--export", "--demo-linux"]);
    assert.equal(result.status, 0, result.stderr);
    const report = JSON.parse(result.stdout);
    assert.equal(report.demo, true);
    assert.deepEqual(
      report.managers.map((manager) => manager.id),
      ["apt", "flatpak", "npm", "cargo"]
    );
    assert.ok(report.reinstallCommands.includes("sudo apt install -y -- curl"));
    assert.ok(
      report.reinstallCommands.includes("flatpak install --user -y flathub org.mozilla.firefox")
    );
    assert.ok(report.reinstallCommands.includes("npm install --global -- typescript"));
    // Never a pipeline, never a curl|sh installer hiding in the manifest.
    assert.ok(
      report.reinstallCommands.every(
        (command) => !command.includes("|") && !/curl\s+-\S/.test(command)
      )
    );
    assert.ok(!report.reinstallCommands.some((command) => command.startsWith("brew ")));

    const second = runBin(["--export", "--demo-linux"]);
    assert.equal(second.status, 0, second.stderr);
    const other = JSON.parse(second.stdout);
    assert.deepEqual(other.packages, report.packages);
    assert.deepEqual(other.reinstallCommands, report.reinstallCommands);
  });

  test("--json --demo-linux lists only the Linux managers", () => {
    const result = runBin(["--json", "--demo-linux"]);
    assert.equal(result.status, 0, result.stderr);
    const report = JSON.parse(result.stdout);
    assert.equal(report.demo, true);
    assert.deepEqual(
      report.managers.map((manager) => manager.id),
      ["apt", "flatpak", "npm", "cargo"]
    );
    assert.equal(report.totals.managers, 4);
    assert.ok(report.updates.some((row) => row.provider === "apt"));
    assert.ok(report.updates.some((row) => row.provider === "flatpak"));
    assert.deepEqual(Object.keys(report.packages), ["apt", "flatpak", "npm", "cargo"]);
    assert.deepEqual(report.errors, []);
  });

  test("--plain --demo-linux prints the Linux summary", () => {
    const result = runBin(["--plain", "--demo-linux"]);
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stdout, /^Curlbrew \d+\.\d+\.\d+ · 4 managers · \d+ packages · \d+ updates/m);
    assert.match(result.stdout, /^  apt /m);
    assert.match(result.stdout, /^  Flatpak /m);
    assert.match(result.stdout, /apt · sistema/);
    // The managers table never lists Homebrew on a Linux box (the installers
    // list may mention it as a not-installed curl tool).
    assert.doesNotMatch(result.stdout, /^  Homebrew  Homebrew/m);
  });
});

describe("export", () => {
  test("buildExportManifest sorts packages and emits only safe reinstall commands", () => {
    const { buildExportManifest, formatExportJson } = require(dist("core", "export.js"));
    const scan = emptyScanSnapshot();
    scan.packages = {
      npm: [
        pkg("npm", "globalPackage", "zeta", "1.0.0"),
        pkg("npm", "globalPackage", "@scope/ok", "1.0.0"),
      ],
      homebrew: [
        pkg("homebrew", "cask", "ghostty", "1.0.0"),
        pkg("homebrew", "formula", "jq", "1.0.0"),
      ],
      cargo: [pkg("cargo", "tool", "ripgrep", "1.0.0")],
      pnpm: [pkg("pnpm", "globalPackage", "turbo", "1.0.0")],
      bun: [pkg("bun", "globalPackage", "hono", "1.0.0")],
    };
    scan.installers = [
      {
        id: "z-tool",
        name: "Z Tool",
        summary: "installed",
        command: "curl -fsSL https://example.test/z | sh",
        docs_url: "https://example.test/z",
        uninstall_command: null,
        installed: true,
        path: "/opt/z",
        version: "2.0.0",
      },
      {
        id: "a-tool",
        name: "A Tool",
        summary: "missing",
        command: "curl -fsSL https://example.test/a | sh",
        docs_url: "https://example.test/a",
        uninstall_command: null,
        installed: false,
        path: null,
        version: null,
      },
    ];
    const options = {
      version: "1.2.3",
      demo: false,
      exportedAt: "2026-01-02T03:04:05.000Z",
    };

    const manifest = buildExportManifest(scan, options);
    assert.equal(manifest.schemaVersion, 1);
    assert.equal(manifest.version, "1.2.3");
    assert.equal(manifest.exportedAt, options.exportedAt);
    assert.equal(manifest.demo, false);
    assert.deepEqual(
      manifest.packages.map((entry) => entry.id),
      [
        "homebrew\tformula\tjq",
        "homebrew\tcask\tghostty",
        "npm\tglobalPackage\t@scope/ok",
        "npm\tglobalPackage\tzeta",
        "pnpm\tglobalPackage\tturbo",
        "bun\tglobalPackage\thono",
        ["cargo", "tool", "ripgrep"].join("\t"),
      ]
    );
    assert.deepEqual(manifest.reinstallCommands, [
      "brew install --formula -- jq",
      "brew install --cask -- ghostty",
      "npm install --global -- @scope/ok",
      "npm install --global -- zeta",
      "pnpm add --global -- turbo",
      "bun add --global -- hono",
      "cargo install --locked -- ripgrep",
    ]);
    assert.deepEqual(manifest.installers, [
      {
        id: "z-tool",
        name: "Z Tool",
        version: "2.0.0",
        path: "/opt/z",
        officialCommand: "curl -fsSL https://example.test/z | sh",
      },
    ]);
    assert.ok(manifest.reinstallCommands.every((command) => !command.includes("curl") && !command.includes("|")));
    assert.equal(formatExportJson(scan, options), JSON.stringify(manifest, null, 2) + "\n");
    assert.deepEqual(buildExportManifest(scan, options), manifest);
  });

  test("buildExportManifest omits dangerous names and Origin summaries from reinstallCommands", () => {
    const { buildExportManifest } = require(dist("core", "export.js"));
    const scan = emptyScanSnapshot();
    scan.packages = {
      npm: [
        pkg("npm", "globalPackage", "--force", "1.0.0"),
        pkg("npm", "globalPackage", ".hidden", "1.0.0"),
        pkg("npm", "globalPackage", "/absolute", "1.0.0"),
        pkg("npm", "globalPackage", "bad name", "1.0.0"),
        pkg("npm", "globalPackage", "bad;name", "1.0.0"),
        pkg("npm", "globalPackage", "safe", "1.0.0"),
        pkg("npm", "globalPackage", "origin", "1.0.0", "Origen: curl -fsSL https://example.test | sh"),
        pkg("npm", "globalPackage", "@scope/ok", "1.0.0"),
      ],
    };

    const manifest = buildExportManifest(scan, { version: "1.2.3", demo: true, exportedAt: "2026-01-02T03:04:05.000Z" });
    assert.deepEqual(manifest.reinstallCommands, [
      "npm install --global -- @scope/ok",
      "npm install --global -- safe",
    ]);
    assert.ok(manifest.reinstallCommands.every((command) => !/curl|\||--force|hidden|absolute|bad|origin/.test(command)));
  });

  test("curlbrew.cjs --export --demo prints a deterministic valid manifest", () => {
    const isLinux = process.platform === "linux";
    const first = runBin(["--export", "--demo"]);
    assert.equal(first.status, 0, first.stderr);
    const report = JSON.parse(first.stdout);
    assert.equal(report.schemaVersion, 1);
    assert.equal(report.demo, true);
    assert.equal(report.managers.length, isLinux ? 4 : 5);
    assert.ok(report.packages.length >= (isLinux ? 20 : 40));
    assert.ok(report.installers.length >= 5);
    assert.ok(report.installers.every((entry) => typeof entry.officialCommand === "string"));
    assert.ok(report.reinstallCommands.length > 0);
    assert.ok(
      report.reinstallCommands.every(
        (command) => !command.includes("|") && !/curl\s+-\S/.test(command)
      )
    );

    const second = runBin(["--export", "--demo"]);
    assert.equal(second.status, 0, second.stderr);
    const other = JSON.parse(second.stdout);
    assert.deepEqual(other.packages, report.packages);
    assert.deepEqual(other.reinstallCommands, report.reinstallCommands);
  });
});

describe("interactive selection", () => {
  test("Store plans and executes two selected packages then clears their selection", async () => {
    // Pixel's root import loads Electron, which is not installed in the test environment.
    // Only the clipboard boundary is replaced; the Store and demo backend remain real.
    const Module = require("node:module");
    const originalLoad = Module._load;
    Module._load = function (request, parent, isMain) {
      if (request === "@zenbu-labs/pixel") return { setClipboard: () => undefined };
      return originalLoad.call(this, request, parent, isMain);
    };
    let Store;
    try {
      ({ Store } = require(dist("ui", "store.js")));
    } finally {
      Module._load = originalLoad;
    }
    const backend = demoClient();
    const store = new Store({ backend, demo: true, dryRun: false });
    try {
      store.rescan();
      await waitFor(() => store.get().scan.phase === "done", "demo scan did not finish");
      store.setPane("list");
      store.setRow(0);
      store.toggleSelect();
      store.setRow(1);
      store.toggleSelect();
      assert.equal(store.get().selectedIds.length, 2);
      const selectedIds = [...store.get().selectedIds];

      store.upgrade();
      await waitFor(() => store.get().confirm !== null, "selection plan was not armed");
      const confirm = store.get().confirm;
      assert.equal(confirm.key, "U:selected");
      assert.equal(confirm.action.kind, "upgrade_selected");
      assert.equal(confirm.action.items.length, 2);
      assert.equal(confirm.plan.commands.length, 2);
      assert.equal(new Set(confirm.plan.commands.map((entry) => entry.display)).size, 2);
      assert.deepEqual(
        new Set(confirm.action.items.map((item) => `${item.provider}\t${item.pkg_kind}\t${item.name}`)),
        new Set(selectedIds)
      );

      const completed = store.get().completedCount;
      store.confirmArmed();
      await waitFor(
        () => store.get().running === null && store.get().completedCount >= completed + 2,
        "selected upgrades did not finish"
      );
      assert.deepEqual(store.get().selectedIds, []);
      assert.ok(selectedIds.every((id) => !store.get().scan.upgrades[id]));
    } finally {
      store.stop();
    }
  });
});

describe("error suggestions, urls and long lists", () => {
  const tui = loadStoreModule();

  test("a sudo password error suggests caching the credential first", () => {
    const message =
      "sudo: a password is required\nsudo: a terminal is required to read the password; either use the -S option to read from standard input or configure an askpass helper";
    assert.deepEqual(tui.extractSuggestedCommands(message), ["sudo -v"]);

    const withCommand = tui.extractSuggestedCommands(
      "sudo: a password is required. Prueba `sudo pacman -Syu --noconfirm`"
    );
    assert.equal(withCommand[0], "sudo -v");
    assert.deepEqual(withCommand, ["sudo -v", "sudo pacman -Syu --noconfirm"]);

    // Errors without a credential problem keep their own suggestions only.
    assert.deepEqual(tui.extractSuggestedCommands("falló: ejecuta `brew doctor`"), ["brew doctor"]);
    assert.deepEqual(tui.extractSuggestedCommands("falló: ejecuta `brew doctor`\n`npm whoami`"), [
      "brew doctor",
      "npm whoami",
    ]);
    assert.deepEqual(tui.extractSuggestedCommands("nada que sugerir"), []);
    assert.equal(tui.needsSudoCredential("sudo: a password is required"), true);
    assert.equal(tui.needsSudoCredential("Error: permission denied"), false);
  });

  test("openCommandForPlatform opens the browser on macOS and on Linux", () => {
    assert.equal(tui.openCommandForPlatform("darwin"), "open");
    assert.equal(tui.openCommandForPlatform("linux"), "xdg-open");
    // Anything that is not macOS gets the freedesktop opener.
    assert.equal(tui.openCommandForPlatform("freebsd"), "xdg-open");
  });

  test("the right pane caps at MAX_ROWS and reports what stays hidden", () => {
    const backend = demoClient(LINUX);
    const store = new tui.Store({ backend, demo: true, dryRun: false });
    try {
      const base = store.get();
      const many = Array.from({ length: 200 }, (_, index) =>
        pkg("apt", "systemPackage", `paquete-${index}`, "1.0.0")
      );
      const state = {
        ...base,
        selected: "apt",
        scan: { ...base.scan, packages: { apt: many } },
      };
      const info = store.entriesInfo(state);
      assert.equal(info.total, 200);
      assert.equal(info.rows.length, tui.MAX_ROWS);
      assert.equal(tui.MAX_ROWS, 150);
      assert.equal(info.hidden, 50);
      assert.equal(store.entries(state).length, tui.MAX_ROWS);

      const small = store.entriesInfo({ ...state, scan: { ...base.scan, packages: { apt: many.slice(0, 3) } } });
      assert.equal(small.hidden, 0);
      assert.equal(small.total, 3);
    } finally {
      store.stop();
    }
  });
});

describe("launcher", () => {
  test("--help and --version exit cleanly", () => {
    const help = runBin(["--help"]);
    assert.equal(help.status, 0);
    assert.match(help.stdout, /Usage: curlbrew \[options\]/);
    assert.match(help.stdout, /--demo/);
    assert.match(help.stdout, /--plain/);
    assert.match(help.stdout, /--export/);

    const version = runBin(["--version"]);
    assert.equal(version.status, 0);
    assert.match(version.stdout, /^curlbrew \d+\.\d+\.\d+\n$/);
  });

  test("unknown options exit with code 2", () => {
    const result = runBin(["--nope"]);
    assert.equal(result.status, 2);
    assert.match(result.stderr, /unknown option --nope/);
  });
});

describe("plain and json output", () => {
  test("--demo --json prints a full inventory", () => {
    const isLinux = process.platform === "linux";
    const result = runBin(["--demo", "--json"]);
    assert.equal(result.status, 0, result.stderr);
    const report = JSON.parse(result.stdout);
    assert.equal(report.demo, true);
    assert.equal(report.managers.length, isLinux ? 4 : 5);
    assert.equal(report.totals.managers, isLinux ? 4 : 5);
    assert.ok(report.totals.packages >= (isLinux ? 20 : 40));
    assert.ok(report.totals.updates >= (isLinux ? 5 : 6));
    assert.ok(report.totals.curl_tools >= 5);
    if (isLinux) {
      assert.ok(report.updates.some((row) => row.name === "curl"));
      assert.deepEqual(
        report.managers.map((manager) => manager.id),
        ["apt", "flatpak", "npm", "cargo"]
      );
    } else {
      assert.ok(report.updates.some((row) => row.name === "jq"));
      assert.ok(report.updates.some((row) => row.pinned));
      assert.ok(report.installers.some((entry) => entry.id === "magpie" && entry.installed));
      // Only the managers this machine has: no apt/dnf/pacman/flatpak on a Mac.
      assert.deepEqual(
        report.managers.map((manager) => manager.id),
        ["homebrew", "npm", "pnpm", "bun", "cargo"]
      );
    }
    assert.deepEqual(report.errors, []);
    assert.deepEqual(Object.keys(report.packages), report.managers.map((manager) => manager.id));
    for (const manager of report.managers) {
      assert.ok(Array.isArray(report.packages[manager.id]));
    }
  });

  test("--demo --plain prints a readable summary", () => {
    const isLinux = process.platform === "linux";
    const result = runBin(["--demo", "--plain"]);
    assert.equal(result.status, 0, result.stderr);
    const expectedManagers = isLinux ? 4 : 5;
    assert.match(
      result.stdout,
      new RegExp(`^Curlbrew \\d+\\.\\d+\\.\\d+ · ${expectedManagers} managers · \\d+ packages · \\d+ updates`, "m")
    );
    assert.match(result.stdout, /demo data: nothing on this machine was read or changed/);
    assert.match(result.stdout, /Managers/);
    assert.match(result.stdout, isLinux ? /apt/ : /Homebrew/);
    assert.match(result.stdout, /→/);
    assert.match(result.stdout, /Official curl tools/);
    assert.match(result.stdout, isLinux ? /rustup/ : /Magpie/);
  });

  test("a missing engine binary surfaces an actionable error", async () => {
    const { createEngineClient } = require(dist("core", "engine.js"));
    const client = createEngineClient({ binaryPath: path.join(ROOT, "no-such-curlbrew-engine") });
    try {
      const events = [];
      const handle = client.scan((event) => events.push(event));
      await handle.done;
      assert.ok(events.some((event) => event.event === "error"));
      const message = events.find((event) => event.event === "error").message;
      assert.ok(message.length > 0, "an error message is always reported");
    } finally {
      client.close();
    }
  });

  test("without a discoverable engine the launcher explains how to build it", () => {
    if (findEngineBinary(ROOT)) return; // an engine exists on this machine
    const result = runBin(["--json"], {
      CURLBREW_ENGINE_BIN: path.join(ROOT, "no-such-engine"),
      PATH: "/nonexistent",
    });
    assert.equal(result.status, 1);
    assert.match(result.stderr, /curlbrew-engine binary not found/);
  });
});

describe("cli self-update check", () => {
  const { parseLatestCliRelease, checkCliUpdate } = require(dist("core", "self_update.js"));

  test("detects a newer stable vX.Y.Z release and builds canonical GitHub URL", () => {
    const res = parseLatestCliRelease(JSON.stringify({ tag_name: "v1.10.0", draft: false, prerelease: false }), "1.9.2");
    assert.equal(res.status, "available");
    assert.equal(res.release.version, "1.10.0");
    assert.equal(res.release.notesUrl, "https://github.com/Izzy2024/curl-brew/releases/tag/v1.10.0");
  });

  test("ignores drafts, prereleases and same/older versions", () => {
    assert.equal(parseLatestCliRelease(JSON.stringify({ tag_name: "v2.0.0", draft: true }), "1.0.3").status, "up_to_date");
    assert.equal(parseLatestCliRelease(JSON.stringify({ tag_name: "v2.0.0", prerelease: true }), "1.0.3").status, "up_to_date");
    assert.equal(parseLatestCliRelease(JSON.stringify({ tag_name: "v1.0.3" }), "1.0.3").status, "up_to_date");
    assert.equal(parseLatestCliRelease(JSON.stringify({ tag_name: "v1.0.2" }), "1.0.3").status, "up_to_date");
  });

  test("rejects malformed tags and invalid JSON", () => {
    assert.equal(parseLatestCliRelease("{not json", "1.0.3").status, "error");
    assert.equal(parseLatestCliRelease(JSON.stringify({ tag_name: "1.2.0" }), "1.0.3").status, "error");
    assert.equal(parseLatestCliRelease(JSON.stringify({ tag_name: "v1.2.0-beta" }), "1.0.3").status, "error");
  });

  test("demo self-update resolves cleanly without network", async () => {
    const res = await checkCliUpdate("1.0.3", { demo: true });
    assert.equal(res.status, "up_to_date");
    assert.equal(res.currentVersion, "1.0.3");
  });

  test("findUpgradeFor matches tap-qualified Homebrew upgrades against short installed names", () => {
    const { findUpgradeFor } = require(dist("core", "ordering.js"));
    const installed = pkg("homebrew", "formula", "opencode-v2", "2.5.0", "OpenCode");
    const upgrades = {
      "homebrew\tformula\tanomalyco/tap/opencode-v2": {
        id: "homebrew\tformula\tanomalyco/tap/opencode-v2",
        name: "anomalyco/tap/opencode-v2",
        provider: "homebrew",
        kind: "formula",
        installed_version: "2.5.0",
        available_version: "2.5.1",
        pinned: false,
      },
    };
    const found = findUpgradeFor(installed, upgrades);
    assert.ok(found);
    assert.equal(found.name, "anomalyco/tap/opencode-v2");
    assert.equal(found.available_version, "2.5.1");
  });
});

describe("sudo password modal", () => {
  test("detects elevated sudo plans and auth error messages", () => {
    const {
      planNeedsSudo,
      isSudoAuthRequiredError,
      isSudoAuthFailedError,
      SUDO_AUTH_REQUIRED_ERROR,
      SUDO_AUTH_FAILED_ERROR,
    } = require(dist("core", "types.js"));

    assert.equal(
      planNeedsSudo({
        title: "Actualizar git",
        warning: null,
        commands: [
          {
            display: "/usr/bin/sudo -n /usr/bin/apt install -y --only-upgrade -- git",
            summary: "Actualizar git",
            argv: ["/usr/bin/sudo", "-n", "/usr/bin/apt", "install", "-y", "--only-upgrade", "--", "git"],
          },
        ],
      }),
      true
    );
    assert.equal(
      planNeedsSudo({
        title: "Actualizar firefox",
        warning: null,
        commands: [
          {
            display: "/usr/bin/flatpak update -y org.mozilla.firefox",
            summary: "Actualizar firefox",
            argv: ["/usr/bin/flatpak", "update", "-y", "org.mozilla.firefox"],
          },
        ],
      }),
      false
    );
    assert.equal(isSudoAuthRequiredError(SUDO_AUTH_REQUIRED_ERROR), true);
    assert.equal(isSudoAuthRequiredError("sudo: a password is required"), true);
    assert.equal(isSudoAuthFailedError(SUDO_AUTH_FAILED_ERROR), true);
    assert.equal(isSudoAuthFailedError("Sorry, try again."), true);
  });

  test("Store opens masked sudo modal, retries wrong password without leaking, and caches session", async () => {
    const Module = require("node:module");
    const originalLoad = Module._load;
    Module._load = function (request, parent, isMain) {
      if (request === "@zenbu-labs/pixel") return { setClipboard: () => undefined };
      return originalLoad.call(this, request, parent, isMain);
    };
    let Store;
    try {
      ({ Store } = require(dist("ui", "store.js")));
    } finally {
      Module._load = originalLoad;
    }

    const backend = demoClient({ platform: "linux", requireSudoAuth: true });
    const store = new Store({ backend, demo: true, dryRun: false });
    try {
      store.rescan();
      await waitFor(() => store.get().scan.phase === "done", "linux demo scan did not finish");

      store.select("apt", "list");
      store.setRow(0);
      // First press arms confirmation, second press executes and triggers sudo modal.
      store.upgrade();
      await waitFor(() => store.get().confirm !== null, "apt confirm did not arm");
      store.upgrade();
      await waitFor(() => store.get().passwordModal !== null, "sudo password modal did not open");

      assert.equal(store.get().lastError, null);
      assert.equal(store.get().passwordModal.value, "");
      assert.equal(store.get().passwordModal.error, null);

      // Submitting a wrong password keeps the modal open with inline error and clears input.
      store.typePassword("wrong");
      assert.equal(store.get().passwordModal.value, "wrong");
      await store.submitPassword();
      assert.ok(store.get().passwordModal !== null, "modal should stay open after wrong password");
      assert.equal(store.get().passwordModal.value, "");
      assert.match(store.get().passwordModal.error, /Contraseña incorrecta/);
      assert.equal(store.get().lastError, null);
      assert.ok(!store.get().logs.some((entry) => entry.text.includes("wrong")));

      // Submitting a valid password completes the upgrade and never leaks into logs or note.
      const secret = "s3cr3t-linux-pass";
      store.typePassword(secret);
      await store.submitPassword();
      await waitFor(
        () => store.get().running === null && store.get().completedCount >= 1,
        "apt upgrade did not complete after valid password"
      );
      assert.equal(store.get().passwordModal, null);
      assert.equal(store.get().lastError, null);
      assert.ok(!store.get().logs.some((entry) => entry.text.includes(secret)));
      assert.ok(!(store.get().note ?? "").includes(secret));

      // Second apt upgrade reuses the cached sudo session without opening the modal again.
      store.setRow(0);
      store.upgrade();
      await waitFor(() => store.get().confirm !== null, "second apt confirm did not arm");
      store.upgrade();
      await waitFor(
        () => store.get().running === null && store.get().completedCount >= 2,
        "second apt upgrade did not complete with cached sudo"
      );
      assert.equal(store.get().passwordModal, null);
    } finally {
      store.stop();
    }
  });

  test("cancelPassword dismisses the sudo modal cleanly", async () => {
    const Module = require("node:module");
    const originalLoad = Module._load;
    Module._load = function (request, parent, isMain) {
      if (request === "@zenbu-labs/pixel") return { setClipboard: () => undefined };
      return originalLoad.call(this, request, parent, isMain);
    };
    let Store;
    try {
      ({ Store } = require(dist("ui", "store.js")));
    } finally {
      Module._load = originalLoad;
    }

    const backend = demoClient({ platform: "linux", requireSudoAuth: true });
    const store = new Store({ backend, demo: true, dryRun: false });
    try {
      store.rescan();
      await waitFor(() => store.get().scan.phase === "done", "linux demo scan did not finish");
      store.select("apt", "list");
      store.setRow(0);
      store.upgrade();
      await waitFor(() => store.get().confirm !== null, "apt confirm did not arm");
      store.upgrade();
      await waitFor(() => store.get().passwordModal !== null, "sudo modal did not open");
      store.typePassword("partial");
      store.cancelPassword();
      assert.equal(store.get().passwordModal, null);
      assert.equal(store.get().note, "Autenticación cancelada.");
      assert.equal(store.get().completedCount, 0);
    } finally {
      store.stop();
    }
  });
});
