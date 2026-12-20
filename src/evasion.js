// src/evasion.js — Stealth Engine v2: Lazy, Non-Destructive Prototype Stealth
// Design invariants:
// 1. NEVER replace genuine C++ native getters/methods when Chromium already returns authentic values
//    (eliminating cross-realm `iframe.contentWindow.Function.prototype.toString` lie-detector flags).
// 2. ONLY patch `Function.prototype.toString` lazily when a JS shim is actually installed.
// 3. ONLY spoof WebGL vendor/renderer if a software renderer (SwiftShader/llvmpipe) is actually detected
//    via a lightweight probe — leaving `WebGL*RenderingContext.prototype.getParameter` untouched native C++
//    on real hardware GPUs.
// 4. NEVER inject a fake `window.chrome.runtime` on regular web pages (real Chrome omits `chrome.runtime`
//    unless an extension grants `externally_connectable`).
// 5. Keep `Object.getOwnPropertyNames(navigator)` empty and leave native `outerWidth`/`outerHeight`,
//    `Permissions.prototype.query`, `getVoices`, `enumerateDevices`, and `getBattery` untouched.
(() => {
    'use strict';

    // ───────────────────────────── 1. Lazy Native Function Masker ─────────────────────────────
    const nativeFunctions = new WeakMap();
    const origToString = Function.prototype.toString;
    let toStringPatched = false;

    function ensureToStringPatched() {
        if (toStringPatched) return;
        toStringPatched = true;
        const customToString = ({
            toString() {
                if (this === customToString) {
                    return 'function toString() { [native code] }';
                }
                if (nativeFunctions.has(this)) {
                    const name = nativeFunctions.get(this);
                    return name ? `function ${name}() { [native code] }` : 'function () { [native code] }';
                }
                return origToString.call(this);
            }
        }).toString;
        nativeFunctions.set(customToString, 'toString');
        try {
            Object.defineProperty(Function.prototype, 'toString', {
                value: customToString,
                writable: true,
                configurable: true,
                enumerable: false,
            });
        } catch (_) {}
    }

    function makeNative(fn, name) {
        ensureToStringPatched();
        const fnName = name !== undefined ? name : (fn.name || '');
        nativeFunctions.set(fn, fnName);
        try {
            Object.defineProperty(fn, 'name', { value: fnName, configurable: true });
        } catch (_) {}
        return fn;
    }

    function defineProtoGetter(proto, prop, getterFn) {
        if (!proto) return;
        const getter = ({ [prop]() { return getterFn.call(this); } })[prop];
        makeNative(getter, `get ${prop}`);
        Object.defineProperty(proto, prop, {
            get: getter,
            set: undefined,
            enumerable: true,
            configurable: true,
        });
    }

    const navProto = Object.getPrototypeOf(navigator) || Navigator.prototype;

    // ───────────────────────────── 2. Navigator.webdriver (Zero-Lie Lazy Guard) ─────────────────────────────
    // When `--disable-blink-features=AutomationControlled` is active, V8 already reports
    // `navigator.webdriver === false` via its genuine C++ getter — leave it untouched so
    // cross-realm `iframe.contentWindow.Function.prototype.toString.call(getter)` sees real native code.
    try {
        if (navigator.webdriver !== false) {
            defineProtoGetter(navProto, 'webdriver', () => false);
        }
        if (Object.prototype.hasOwnProperty.call(navigator, 'webdriver')) {
            delete navigator.webdriver;
        }
    } catch (_) {}

    // ───────────────────────────── 3. window.chrome Environment (Only When Missing) ─────────────────────────────
    // Modern `--headless=new` already exposes native `window.chrome.{app, csi, loadTimes}` (and omits
    // `chrome.runtime` on regular origins, matching headful Chrome). Fill only missing legacy properties.
    if (!window.chrome) {
        window.chrome = {};
    }
    if (!window.chrome.csi) {
        window.chrome.csi = makeNative(({ csi() {} }).csi, 'csi');
    }
    if (!window.chrome.loadTimes) {
        window.chrome.loadTimes = makeNative(({
            loadTimes() {
                const now = Date.now() / 1000;
                return {
                    commitLoadTime: now - 0.2,
                    connectionInfo: 'h2',
                    finishDocumentLoadTime: now - 0.05,
                    finishLoadTime: now,
                    firstPaintAfterLoadTime: 0,
                    firstPaintTime: now - 0.15,
                    navigationType: 'Other',
                    requestTime: now - 0.3,
                    startLoadTime: now - 0.3,
                    wasAlternateProtocolAvailable: false,
                    wasFetchedViaSpdy: true,
                    wasNpnNegotiated: true,
                    npnNegotiatedProtocol: 'h2'
                };
            }
        }).loadTimes, 'loadTimes');
    }
    if (!window.chrome.app) {
        window.chrome.app = {
            isInstalled: false,
            InstallState: { DISABLED: 'disabled', INSTALLED: 'installed', NOT_INSTALLED: 'not_installed' },
            RunningState: { CANNOT_RUN: 'cannot_run', READY_TO_RUN: 'ready_to_run', RUNNING: 'running' },
            getDetails: makeNative(({ getDetails() { return null; } }).getDetails, 'getDetails'),
            getIsInstalled: makeNative(({ getIsInstalled() { return false; } }).getIsInstalled, 'getIsInstalled'),
            installState: makeNative(({ installState() { return 'not_installed'; } }).installState, 'installState'),
        };
    }

    // ───────────────────────────── 4. PluginArray & MimeTypeArray (Only When Empty) ─────────────────────────────
    if (!navigator.plugins || navigator.plugins.length === 0 || !(navigator.plugins instanceof PluginArray)) {
        const pluginData = [
            { name: 'PDF Viewer', filename: 'internal-pdf-viewer', description: 'Portable Document Format', mime: 'application/pdf' },
            { name: 'Chrome PDF Viewer', filename: 'internal-pdf-viewer', description: 'Portable Document Format', mime: 'application/pdf' },
            { name: 'Chromium PDF Viewer', filename: 'internal-pdf-viewer', description: 'Portable Document Format', mime: 'application/pdf' },
            { name: 'Microsoft Edge PDF Viewer', filename: 'internal-pdf-viewer', description: 'Portable Document Format', mime: 'application/pdf' },
            { name: 'WebKit built-in PDF', filename: 'internal-pdf-viewer', description: 'Portable Document Format', mime: 'application/pdf' }
        ];
        try {
            const plugins = Object.create(PluginArray.prototype);
            const mimeTypes = Object.create(MimeTypeArray.prototype);

            pluginData.forEach((p, idx) => {
                const plugin = Object.create(Plugin.prototype);
                const mimeType = Object.create(MimeType.prototype);

                Object.defineProperties(mimeType, {
                    type: { value: p.mime, enumerable: true },
                    suffixes: { value: 'pdf', enumerable: true },
                    description: { value: p.description, enumerable: true },
                    enabledPlugin: { value: plugin, enumerable: true },
                });

                Object.defineProperties(plugin, {
                    name: { value: p.name, enumerable: true },
                    filename: { value: p.filename, enumerable: true },
                    description: { value: p.description, enumerable: true },
                    length: { value: 1, enumerable: true },
                    0: { value: mimeType, enumerable: true },
                });

                plugins[idx] = plugin;
                plugins[p.name] = plugin;
                mimeTypes[idx] = mimeType;
                mimeTypes[p.mime] = mimeType;
            });

            const pluginItem = makeNative(({ item(i) { return plugins[i] || null; } }).item, 'item');
            const pluginNamedItem = makeNative(({ namedItem(name) { return plugins[name] || null; } }).namedItem, 'namedItem');
            const pluginRefresh = makeNative(({ refresh() {} }).refresh, 'refresh');

            const iterFn = makeNative(function () {
                let i = 0;
                const self = this;
                return {
                    next() {
                        return i < self.length ? { value: self[i++], done: false } : { value: undefined, done: true };
                    }
                };
            }, 'values');

            Object.defineProperties(plugins, {
                length: { value: pluginData.length, enumerable: false },
                item: { value: pluginItem, enumerable: false },
                namedItem: { value: pluginNamedItem, enumerable: false },
                refresh: { value: pluginRefresh, enumerable: false },
                [Symbol.iterator]: { value: iterFn, enumerable: false },
            });

            const mimeItem = makeNative(({ item(i) { return mimeTypes[i] || null; } }).item, 'item');
            const mimeNamedItem = makeNative(({ namedItem(name) { return mimeTypes[name] || null; } }).namedItem, 'namedItem');

            Object.defineProperties(mimeTypes, {
                length: { value: pluginData.length, enumerable: false },
                item: { value: mimeItem, enumerable: false },
                namedItem: { value: mimeNamedItem, enumerable: false },
                [Symbol.iterator]: { value: iterFn, enumerable: false },
            });

            defineProtoGetter(navProto, 'plugins', () => plugins);
            defineProtoGetter(navProto, 'mimeTypes', () => mimeTypes);
        } catch (_) {}
    }

    // ───────────────────────────── 5. OS-Consistent WebGL Fallback (Only If Software GPU) ─────────────────────────────
    // Probe once on a tiny canvas. On real hardware GPUs, NEVER touch `WebGL*RenderingContext.prototype.getParameter`
    // so cross-realm `Function.prototype.toString` stays 100% native C++. Only patch on SwiftShader/llvmpipe hosts.
    try {
        const isSoftwareRenderer = (val) => {
            if (!val || typeof val !== 'string') return true;
            const low = val.toLowerCase();
            return low.includes('swiftshader') || low.includes('llvmpipe') || low.includes('softpipe') || low.includes('basic render driver');
        };

        let needsWebGLSpoof = false;
        try {
            const probeCanvas = typeof OffscreenCanvas !== 'undefined'
                ? new OffscreenCanvas(1, 1)
                : (document && document.createElement ? document.createElement('canvas') : null);
            const probeGl = probeCanvas ? (probeCanvas.getContext('webgl2') || probeCanvas.getContext('webgl')) : null;
            if (probeGl) {
                const ext = probeGl.getExtension('WEBGL_debug_renderer_info');
                if (ext) {
                    const rawVendor = probeGl.getParameter(ext.UNMASKED_VENDOR_WEBGL);
                    const rawRenderer = probeGl.getParameter(ext.UNMASKED_RENDERER_WEBGL);
                    needsWebGLSpoof = isSoftwareRenderer(rawRenderer) || isSoftwareRenderer(rawVendor);
                }
                const loseCtx = probeGl.getExtension('WEBGL_lose_context');
                if (loseCtx) loseCtx.loseContext();
            }
        } catch (_) {}

        if (needsWebGLSpoof) {
            const uaStr = navigator.userAgent || '';
            const webglFallback = uaStr.includes('Mac OS X')
                ? { vendor: 'Google Inc. (Apple)', renderer: 'ANGLE (Apple, ANGLE Metal Renderer: Apple M2, Unspecified Version)' }
                : uaStr.includes('Linux') && !uaStr.includes('Android')
                    ? { vendor: 'Google Inc. (Intel)', renderer: 'ANGLE (Intel, Mesa Intel(R) UHD Graphics 630 (CFL GT2), OpenGL 4.6)' }
                    : { vendor: 'Google Inc. (NVIDIA)', renderer: 'ANGLE (NVIDIA, NVIDIA GeForce RTX 4070 Direct3D11 vs_5_0 ps_5_0, D3D11)' };

            const patchWebGLProto = (proto) => {
                if (!proto || !proto.getParameter) return;
                const origGetParam = proto.getParameter;
                const guardedGetParam = ({
                    getParameter(param) {
                        const real = origGetParam.call(this, param);
                        if (param === 37445) {
                            const realRenderer = origGetParam.call(this, 37446);
                            if (isSoftwareRenderer(realRenderer) || isSoftwareRenderer(real)) {
                                return webglFallback.vendor;
                            }
                            return real;
                        }
                        if (param === 37446) {
                            if (isSoftwareRenderer(real)) {
                                return webglFallback.renderer;
                            }
                            return real;
                        }
                        return real;
                    }
                }).getParameter;
                makeNative(guardedGetParam, 'getParameter');
                proto.getParameter = guardedGetParam;
            };

            if (window.WebGLRenderingContext) patchWebGLProto(WebGLRenderingContext.prototype);
            if (window.WebGL2RenderingContext) patchWebGLProto(WebGL2RenderingContext.prototype);
        }
    } catch (_) {}

    // ───────────────────────────── 6. Hardware, Language & Connection Fallbacks (Only When Missing) ─────────────────────────────
    try {
        if (!navigator.languages || navigator.languages.length === 0) {
            const langs = Object.freeze(['en-US', 'en']);
            defineProtoGetter(navProto, 'languages', () => langs);
        }
        if (!navigator.hardwareConcurrency || navigator.hardwareConcurrency < 2) {
            defineProtoGetter(navProto, 'hardwareConcurrency', () => 8);
        }
        if (!navigator.deviceMemory || navigator.deviceMemory < 2) {
            defineProtoGetter(navProto, 'deviceMemory', () => 8);
        }
        if (!navigator.connection) {
            const connection = {
                downlink: 10,
                effectiveType: '4g',
                rtt: 50,
                saveData: false,
                onchange: null
            };
            defineProtoGetter(navProto, 'connection', () => connection);
        }
    } catch (_) {}
})();
