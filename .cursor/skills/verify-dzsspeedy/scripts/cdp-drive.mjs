#!/usr/bin/env node
/**
 * Zero-dependency CDP driver for DzsSpeedy's Edge WebView2 window (Node 22+/24+).
 * Usage:
 *   node cdp-drive.mjs snapshot   --port 9222 [--out path.json]
 *   node cdp-drive.mjs screenshot --port 9222 --out path.png
 *   node cdp-drive.mjs click      --port 9222 [--role <role>] [--name <text>] [--text <text>] [--selector <css>]
 *   node cdp-drive.mjs fill       --port 9222 [--placeholder <text> | --selector <css>] --value <text>
 *   node cdp-drive.mjs wait-text  --port 9222 --text <substring> [--timeout 15000]
 *   node cdp-drive.mjs eval       --port 9222 --expr "<js>"
 */

import fs from "node:fs";
import path from "node:path";

function parseArgs(argv) {
  const cmd = argv[2];
  const opts = {};
  for (let i = 3; i < argv.length; i++) {
    const a = argv[i];
    if (a.startsWith("--")) {
      const k = a.slice(2);
      const v = argv[i + 1] && !argv[i + 1].startsWith("--") ? argv[++i] : "true";
      opts[k] = v;
    }
  }
  return { cmd, opts };
}

async function getPageWsUrl(port) {
  const res = await fetch(`http://127.0.0.1:${port}/json/list`);
  if (!res.ok) throw new Error(`CDP /json/list failed: HTTP ${res.status}`);
  const targets = await res.json();
  const page = targets.find((t) => t.type === "page" && t.webSocketDebuggerUrl);
  if (!page) throw new Error(`No inspectable WebView2 page target found on port ${port}`);
  return page;
}

class CdpClient {
  constructor(wsUrl) {
    this.wsUrl = wsUrl;
    this.id = 0;
    this.pending = new Map();
  }

  connect() {
    return new Promise((resolve, reject) => {
      this.ws = new WebSocket(this.wsUrl);
      this.ws.addEventListener("open", () => resolve());
      this.ws.addEventListener("error", (e) => reject(new Error(`CDP WS error: ${e.message || e}`)));
      this.ws.addEventListener("message", (ev) => {
        const msg = JSON.parse(String(ev.data));
        if (msg.id && this.pending.has(msg.id)) {
          const { resolve, reject } = this.pending.get(msg.id);
          this.pending.delete(msg.id);
          if (msg.error) reject(new Error(`CDP ${msg.error.code}: ${msg.error.message}`));
          else resolve(msg.result);
        }
      });
    });
  }

  send(method, params = {}) {
    const id = ++this.id;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }

  async evalJson(expression) {
    const res = await this.send("Runtime.evaluate", {
      expression,
      awaitPromise: true,
      returnByValue: true,
    });
    if (res.exceptionDetails) {
      throw new Error(`Page JS exception: ${res.exceptionDetails.text}`);
    }
    return res.result?.value;
  }

  close() {
    this.ws?.close();
  }
}

function ensureParent(filePath) {
  fs.mkdirSync(path.dirname(path.resolve(filePath)), { recursive: true });
}

async function main() {
  const { cmd, opts } = parseArgs(process.argv);
  const port = Number(opts.port || 9222);
  if (!cmd) {
    console.error("Usage: node cdp-drive.mjs <snapshot|screenshot|click|fill|wait-text|eval> --port <port> ...");
    process.exit(2);
  }

  const page = await getPageWsUrl(port);
  const cdp = new CdpClient(page.webSocketDebuggerUrl);
  await cdp.connect();

  try {
    await cdp.send("Page.enable");
    await cdp.send("Runtime.enable");

    if (cmd === "snapshot") {
      const snap = await cdp.evalJson(`(() => {
        const tabs = [...document.querySelectorAll('[role="tab"]')].map(el => ({
          text: el.textContent?.trim() || '',
          selected: el.getAttribute('aria-selected') === 'true'
        }));
        const chips = [...document.querySelectorAll('.MuiChip-root')].map(el => el.textContent?.trim() || '');
        const inputs = [...document.querySelectorAll('input, select, [role="combobox"]')].map(el => ({
          tag: el.tagName.toLowerCase(),
          type: el.getAttribute('type'),
          placeholder: el.getAttribute('placeholder'),
          value: el.value ?? el.textContent?.trim() ?? '',
          checked: el.type === 'checkbox' ? el.checked : undefined
        }));
        return {
          title: document.title,
          url: location.href,
          tabs,
          chips,
          inputs,
          visibleText: (document.body.innerText || '').slice(0, 6000)
        };
      })()`);
      const outJson = JSON.stringify(snap, null, 2);
      if (opts.out) {
        ensureParent(opts.out);
        fs.writeFileSync(opts.out, outJson, "utf8");
      }
      console.log(outJson);
    } else if (cmd === "screenshot") {
      if (!opts.out) throw new Error("--out <path.png> is required for screenshot");
      const { data } = await cdp.send("Page.captureScreenshot", { format: "png" });
      ensureParent(opts.out);
      fs.writeFileSync(opts.out, Buffer.from(data, "base64"));
      console.log(JSON.stringify({ status: "ok", out: path.resolve(opts.out), bytes: Buffer.byteLength(data, "base64") }));
    } else if (cmd === "click") {
      const role = opts.role || "";
      const name = opts.name || opts.text || "";
      const selector = opts.selector || "";
      const result = await cdp.evalJson(`(() => {
        const role = ${JSON.stringify(role)};
        const name = ${JSON.stringify(name)};
        const selector = ${JSON.stringify(selector)};
        let candidates = selector
          ? [...document.querySelectorAll(selector)]
          : role
            ? [...document.querySelectorAll('[role="' + role + '"]')]
            : [...document.querySelectorAll('button, [role="button"], [role="tab"], input[type="checkbox"], .MuiChip-root, .MuiButtonBase-root')];
        if (name) {
          candidates = candidates.filter(el => {
            const label = (el.getAttribute('aria-label') || el.getAttribute('title') || el.textContent || '').trim();
            return label === name || label.includes(name);
          });
        }
        const target = candidates[0];
        if (!target) return { ok: false, error: 'No matching element found', role, name, selector };
        target.scrollIntoView({ block: 'center' });
        target.click();
        return { ok: true, tag: target.tagName.toLowerCase(), text: (target.textContent || '').trim().slice(0, 120) };
      })()`);
      console.log(JSON.stringify(result));
      if (!result.ok) process.exit(1);
    } else if (cmd === "fill") {
      const placeholder = opts.placeholder || "";
      const selector = opts.selector || "";
      const value = opts.value ?? "";
      const result = await cdp.evalJson(`(() => {
        const placeholder = ${JSON.stringify(placeholder)};
        const selector = ${JSON.stringify(selector)};
        const value = ${JSON.stringify(value)};
        const el = selector
          ? document.querySelector(selector)
          : [...document.querySelectorAll('input, textarea')].find(i => (i.getAttribute('placeholder') || '').includes(placeholder));
        if (!el) return { ok: false, error: 'Input not found', placeholder, selector };
        const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')?.set;
        el.focus();
        setter ? setter.call(el, value) : (el.value = value);
        el.dispatchEvent(new Event('input', { bubbles: true }));
        el.dispatchEvent(new Event('change', { bubbles: true }));
        return { ok: true, value: el.value };
      })()`);
      console.log(JSON.stringify(result));
      if (!result.ok) process.exit(1);
    } else if (cmd === "wait-text") {
      const text = opts.text || "";
      const timeout = Number(opts.timeout || 15000);
      const start = Date.now();
      while (Date.now() - start < timeout) {
        const found = await cdp.evalJson(`(document.body.innerText || '').includes(${JSON.stringify(text)})`);
        if (found) {
          console.log(JSON.stringify({ ok: true, text, elapsed_ms: Date.now() - start }));
          return;
        }
        await new Promise((r) => setTimeout(r, 250));
      }
      console.error(JSON.stringify({ ok: false, error: `Timed out waiting for text: ${text}`, timeout }));
      process.exit(1);
    } else if (cmd === "eval") {
      if (!opts.expr) throw new Error("--expr is required for eval");
      const value = await cdp.evalJson(opts.expr);
      console.log(JSON.stringify({ ok: true, value }, null, 2));
    } else {
      throw new Error(`Unknown command: ${cmd}`);
    }
  } finally {
    cdp.close();
  }
}

main().catch((err) => {
  console.error(err?.stack || String(err));
  process.exit(1);
});
