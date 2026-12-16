// src/adblock.rs — Rust 2021: native Brave adblock-rust engine (EasyList/uBO network, surrogates, cosmetic & scriptlets)
use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use adblock::cosmetic_filter_cache::ProceduralOrActionFilter;
use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;
use adblock::resources::{MimeType, PermissionMask, Resource, ResourceType};
use adblock::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
use serde_json::{json, Value};

use crate::error::{DriverError, DriverResult};

/// Built-in high-signal EasyList / EasyPrivacy / uBO ruleset for zero-config `adblock=True`.
/// Covers major ad networks, telemetry/analytics trackers, surrogate redirects, and common ad slots.
pub const DEFAULT_FILTER_LIST: &str = r#"
! --- Surrogate redirects (prevent anti-adblock / broken page callbacks) ---
||pagead2.googlesyndication.com/pagead/js/adsbygoogle.js$script,redirect=googlesyndication_adsbygoogle.js
||www.google-analytics.com/analytics.js$script,redirect=google-analytics_analytics.js
||www.google-analytics.com/ga.js$script,redirect=google-analytics_ga.js
||www.googletagmanager.com/gtm.js$script,redirect=googletagmanager_gtm.js
||www.googletagmanager.com/gtag/js$script,redirect=googletagmanager_gtm.js
||www.googletagservices.com/tag/js/gpt.js$script,redirect=googletagservices_gpt.js
||securepubads.g.doubleclick.net/tag/js/gpt.js$script,redirect=googletagservices_gpt.js
||static.doubleclick.net/instream/ad_status.js$script,redirect=noopjs

! --- Major ad networks & exchanges ---
||doubleclick.net^$third-party
||googlesyndication.com^$third-party
||googleadservices.com^$third-party
||adservice.google.com^
||pagead2.googleadservices.com^
||tpc.googlesyndication.com^
||amazon-adsystem.com^$third-party
||adnxs.com^$third-party
||rubiconproject.com^$third-party
||pubmatic.com^$third-party
||openx.net^$third-party
||criteo.com^$third-party
||criteo.net^$third-party
||outbrain.com^$third-party
||taboola.com^$third-party
||mgid.com^$third-party
||revcontent.com^$third-party
||adroll.com^$third-party
||adsrvr.org^$third-party
||casalemedia.com^$third-party
||indexww.com^$third-party
||sharethrough.com^$third-party
||smartadserver.com^$third-party
||yieldmo.com^$third-party
||teads.tv^$third-party
||spotxchange.com^$third-party
||media.net^$third-party
||popads.net^
||popcash.net^
||propellerads.com^
||exoclick.com^
||juicyads.com^
||trafficjunky.net^
||bidvertiser.com^
||adsterra.com^
||hilltopads.net^
||monetag.com^
||carbonads.net^$third-party
||buysellads.com^$third-party
||moatads.com^$third-party
||serving-sys.com^$third-party
||flashtalking.com^$third-party
||ads.yahoo.com^$third-party
||advertising.com^$third-party
||adform.net^$third-party
||bidswitch.net^$third-party
||33across.com^$third-party
||lijit.com^$third-party
||sovrn.com^$third-party
||triplelift.com^$third-party
||gumgum.com^$third-party
||adcolony.com^$third-party
||unityads.unity3d.com^$third-party
||applovin.com^$third-party
||vungle.com^$third-party
||inmobi.com^$third-party
||ads.linkedin.com^$third-party
||ads.pinterest.com^$third-party
||ads-twitter.com^$third-party
||static.ads-twitter.com^$third-party
||analytics.tiktok.com^$third-party
||business-api.tiktok.com^$third-party
||tr.snapchat.com^$third-party
||sc-static.net/scevent.min.js$script,third-party

! --- Analytics, telemetry & tracking pixels ---
||google-analytics.com^$third-party
||analytics.google.com^$third-party
||stats.g.doubleclick.net^
||connect.facebook.net/*/fbevents.js$script,third-party
||facebook.com/tr/$image,ping,xmlhttprequest,third-party
||pixel.facebook.com^$third-party
||bat.bing.com^$third-party
||clarity.ms^$third-party
||hotjar.com^$third-party
||static.hotjar.com^$third-party
||cdn.mxpnl.com^$third-party
||api-js.mixpanel.com^$third-party
||cdn.segment.com^$third-party
||api.segment.io^$third-party
||cdn.amplitude.com^$third-party
||api.amplitude.com^$third-party
||mc.yandex.ru^$third-party
||top-fwz1.mail.ru^$third-party
||scorecardresearch.com^$third-party
||quantserve.com^$third-party
||bam.nr-data.net^$third-party
||js-agent.newrelic.com^$third-party
||fullstory.com^$third-party
||cdn.logrocket.io^$third-party
||cdn.heapanalytics.com^$third-party
||browser.sentry-cdn.com^$third-party
||datadoghq-browser-agent.com^$third-party
||omtrdc.net^$third-party
||2o7.net^$third-party
||demdex.net^$third-party
||krxd.net^$third-party
||bluekai.com^$third-party
||rlcdn.com^$third-party
||tapad.com^$third-party
||static.chartbeat.com^$third-party
||cdn.parsely.com^$third-party

! --- YouTube network, player JSON & cosmetic ad blocking ---
||youtube.com/api/stats/ads
||youtube.com/pagead/
||youtube.com/ptracking
||youtube.com/get_midroll_info
youtube.com##+js(set-constant, ytInitialPlayerResponse.adPlacements, undefined)
youtube.com##+js(set-constant, ytInitialPlayerResponse.playerAds, undefined)
youtube.com##+js(json-prune, adPlacements playerAds playerResponse.adPlacements playerResponse.playerAds, videoDetails)
youtube.com###masthead-ad
youtube.com###player-ads
youtube.com##ytd-ad-slot-renderer
youtube.com##ytd-in-feed-ad-layout-renderer
youtube.com##ytd-display-ad-renderer
youtube.com##ytd-promoted-sparkles-web-renderer
youtube.com##ytd-promoted-video-renderer
youtube.com##ytd-banner-promo-renderer
youtube.com##ytd-player-legacy-desktop-watch-ads-renderer
youtube.com##.ytp-ad-module
youtube.com##.ytp-ad-overlay-container
youtube.com##ytd-engagement-panel-section-list-renderer[target-id="engagement-panel-ads"]

! --- Facebook ads, Sponsored GraphQL feed pruning & Right Rail hiding ---
||an.facebook.com^
||facebook.com/ajax/bz$ping,xmlhttprequest
facebook.com##+js(json-prune-objects, sponsored_data|category=SPONSORED)
facebook.com##div[data-pagelet="RightRail"] div:has(> div a[href*="/ads/"])
facebook.com##div[data-pagelet^="FeedUnit_"]:has(a[href*="/ads/about"])
facebook.com##div[data-pagelet^="FeedUnit_"]:has(a[attributionsrc*="/privacy_sandbox/"])
facebook.com##div[role="article"]:has(a[href*="/ads/about"])
facebook.com##div[role="article"]:has(a[href*="ad_id="])
facebook.com##div[role="article"]:has(a[attributionsrc*="/privacy_sandbox/"])

! --- High-confidence cosmetic ad slots ---
##ins.adsbygoogle
##div[id^="google_ads_iframe"]
##div[id^="div-gpt-ad"]
##iframe[id^="google_ads_iframe"]
##[data-google-query-id]
##[data-ad-slot]
##.adsbygoogle
##.ad-banner
##.ad-container
##.ad-slot
##.ad-wrapper
##.advertisement
##.sponsored-ad
##.taboola-container
##.OUTBRAIN
"#;

// 1x1 transparent GIF (43 bytes)
const GIF_1X1_B64: &str = "R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";
// 2x2 transparent PNG
const PNG_2X2_B64: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAABytg0kAAAAC0lEQVQI12NgwAcAABQAAf2S8nAAAAAASUVORK5CYII=";

fn text_resource(name: &str, aliases: &[&str], mime: MimeType, body: &str) -> Resource {
    Resource {
        name: name.to_string(),
        aliases: aliases.iter().map(|s| s.to_string()).collect(),
        kind: ResourceType::Mime(mime),
        content: BASE64_STANDARD.encode(body.as_bytes()),
        dependencies: Vec::new(),
        permission: PermissionMask::default(),
    }
}

fn raw_resource(name: &str, aliases: &[&str], mime: MimeType, b64: &str) -> Resource {
    Resource {
        name: name.to_string(),
        aliases: aliases.iter().map(|s| s.to_string()).collect(),
        kind: ResourceType::Mime(mime),
        content: b64.to_string(),
        dependencies: Vec::new(),
        permission: PermissionMask::default(),
    }
}

fn template_scriptlet(name: &str, aliases: &[&str], js_template: &str) -> Resource {
    Resource {
        name: name.to_string(),
        aliases: aliases.iter().map(|s| s.to_string()).collect(),
        kind: ResourceType::Template,
        content: BASE64_STANDARD.encode(js_template.as_bytes()),
        dependencies: Vec::new(),
        permission: PermissionMask::default(),
    }
}

/// Built-in uBlock-compatible surrogate redirects & scriptlets.
pub fn default_resources() -> Vec<Resource> {
    vec![
        // --- Redirect surrogates ---
        text_resource(
            "noopjs",
            &["noop.js", "empty", "blank-js"],
            MimeType::ApplicationJavascript,
            "(() => {})();\n",
        ),
        text_resource(
            "noopcss",
            &["noop.css", "blank-css"],
            MimeType::TextCss,
            "/* noop */\n",
        ),
        text_resource(
            "nooptext",
            &["noop.txt", "blank-text"],
            MimeType::TextPlain,
            "",
        ),
        text_resource(
            "noophtml",
            &["noop.html", "blank-html"],
            MimeType::TextHtml,
            "<!DOCTYPE html><html><head></head><body></body></html>",
        ),
        text_resource(
            "noopjson",
            &["noop.json"],
            MimeType::ApplicationJson,
            "{}",
        ),
        raw_resource(
            "1x1.gif",
            &["1x1-transparent.gif", "noopgif"],
            MimeType::ImageGif,
            GIF_1X1_B64,
        ),
        raw_resource(
            "2x2.png",
            &["2x2-transparent.png", "3x2.png", "32x32.png", "nooppng"],
            MimeType::ImagePng,
            PNG_2X2_B64,
        ),
        text_resource(
            "googlesyndication_adsbygoogle.js",
            &["googlesyndication.com/adsbygoogle.js"],
            MimeType::ApplicationJavascript,
            r#"(() => {
  const q = window.adsbygoogle;
  const stub = Array.isArray(q) ? q : [];
  stub.loaded = true;
  stub.push = function() { return 0; };
  window.adsbygoogle = stub;
})();"#,
        ),
        text_resource(
            "google-analytics_analytics.js",
            &["google-analytics.com/analytics.js"],
            MimeType::ApplicationJavascript,
            r#"(() => {
  const noop = () => {};
  const ga = function() {
    const args = Array.from(arguments);
    for (const a of args) {
      if (typeof a === 'function') { try { a(); } catch(_) {} }
      else if (a && typeof a === 'object' && typeof a.hitCallback === 'function') {
        try { setTimeout(a.hitCallback, 1); } catch(_) {}
      }
    }
  };
  ga.q = []; ga.l = Date.now(); ga.loaded = true;
  ga.getAll = () => []; ga.getByName = () => ({ get: noop, set: noop, send: noop });
  ga.create = noop; ga.remove = noop;
  const name = window.GoogleAnalyticsObject || 'ga';
  window[name] = ga;
})();"#,
        ),
        text_resource(
            "google-analytics_ga.js",
            &["google-analytics.com/ga.js"],
            MimeType::ApplicationJavascript,
            r#"(() => {
  const noop = () => {};
  const tracker = { _trackPageview: noop, _trackEvent: noop, _setAccount: noop, _setDomainName: noop };
  window._gat = { _getTracker: () => tracker, _createTracker: () => tracker, _getTrackerByName: () => tracker };
  window._gaq = { push: (a) => { if (typeof a === 'function') { try { a(); } catch(_) {} } return 0; } };
})();"#,
        ),
        text_resource(
            "googletagmanager_gtm.js",
            &["googletagmanager.com/gtm.js"],
            MimeType::ApplicationJavascript,
            r#"(() => {
  const dl = Array.isArray(window.dataLayer) ? window.dataLayer : [];
  const origPush = dl.push.bind(dl);
  dl.push = function(item) {
    if (item && typeof item === 'object' && typeof item.eventCallback === 'function') {
      try { setTimeout(item.eventCallback, 1); } catch(_) {}
    }
    return origPush(item);
  };
  window.dataLayer = dl;
  if (!window.gtag) { window.gtag = function() { dl.push(arguments); }; }
})();"#,
        ),
        text_resource(
            "googletagservices_gpt.js",
            &["googletagservices.com/gpt.js"],
            MimeType::ApplicationJavascript,
            r#"(() => {
  const noop = () => {};
  const slot = {
    addService: function() { return this; },
    setTargeting: function() { return this; },
    clearTargeting: function() { return this; },
    defineSizeMapping: function() { return this; },
    setCollapseEmptyDiv: function() { return this; },
    getSlotElementId: () => '',
  };
  const pubads = {
    addEventListener: noop, removeEventListener: noop,
    enableSingleRequest: noop, collapseEmptyDivs: noop,
    setTargeting: noop, clearTargeting: noop, refresh: noop,
    getSlots: () => [], disableInitialLoad: noop,
  };
  const gt = window.googletag || {};
  gt.apiReady = true;
  gt.pubadsReady = true;
  gt.defineSlot = () => slot;
  gt.defineOutOfPageSlot = () => slot;
  gt.destroySlots = () => true;
  gt.display = noop;
  gt.enableServices = noop;
  gt.pubads = () => pubads;
  gt.sizeMapping = () => ({ addSize: function() { return this; }, build: () => [] });
  const q = Array.isArray(gt.cmd) ? gt.cmd.slice() : [];
  gt.cmd = { push: (fn) => { if (typeof fn === 'function') { try { fn(); } catch(_) {} } return 0; } };
  window.googletag = gt;
  for (const fn of q) { if (typeof fn === 'function') { try { fn(); } catch(_) {} } }
})();"#,
        ),

        // --- Scriptlets (`##+js(...)`) ---
        template_scriptlet(
            "set-constant.js",
            &["set-constant", "set", "set.js"],
            r#"(() => {
  const chain = '{{1}}';
  const rawVal = '{{2}}';
  if (!chain || chain === ('{' + '{1}}')) return;
  let val;
  if (rawVal === 'undefined') val = undefined;
  else if (rawVal === 'false') val = false;
  else if (rawVal === 'true') val = true;
  else if (rawVal === 'null') val = null;
  else if (rawVal === 'noopFunc') val = function() {};
  else if (rawVal === 'trueFunc') val = function() { return true; };
  else if (rawVal === 'falseFunc') val = function() { return false; };
  else if (rawVal === 'emptyObj') val = {};
  else if (rawVal === 'emptyArr') val = [];
  else if (rawVal === 'emptyStr' || rawVal === "''") val = '';
  else if (/^-?\d+(\.\d+)?$/.test(rawVal)) val = Number(rawVal);
  else val = rawVal;

  const trapChain = (owner, parts, idx) => {
    if (!owner || (typeof owner !== 'object' && typeof owner !== 'function')) return;
    const prop = parts[idx];
    if (idx === parts.length - 1) {
      try {
        Object.defineProperty(owner, prop, {
          configurable: true,
          get: () => val,
          set: () => {},
        });
      } catch (_) {
        try { owner[prop] = val; } catch (_) {}
      }
      return;
    }
    const existing = owner[prop];
    if (existing && (typeof existing === 'object' || typeof existing === 'function')) {
      trapChain(existing, parts, idx + 1);
    }
    const desc = Object.getOwnPropertyDescriptor(owner, prop);
    if (desc && desc.configurable === false) return;
    const prevGet = desc && desc.get;
    const prevSet = desc && desc.set;
    let current = prevGet ? prevGet.call(owner) : existing;
    try {
      Object.defineProperty(owner, prop, {
        configurable: true,
        get: () => (prevGet ? prevGet.call(owner) : current),
        set: (next) => {
          if (prevSet) prevSet.call(owner, next);
          else current = next;
          if (next && (typeof next === 'object' || typeof next === 'function')) {
            trapChain(next, parts, idx + 1);
          }
        },
      });
    } catch (_) {}
  };

  const parts = chain.split('.').filter(Boolean);
  if (parts[0] === 'window' && parts.length > 1) parts.shift();
  if (parts.length) trapChain(window, parts, 0);
})();"#,
        ),
        template_scriptlet(
            "abort-on-property-read.js",
            &["abort-on-property-read", "aopr", "aopr.js"],
            r#"(() => {
  const chain = '{{1}}';
  if (!chain || chain === ('{' + '{1}}')) return;
  const magic = '__bd_aopr_' + Math.random().toString(36).slice(2);
  const parts = chain.split('.');
  const last = parts.pop();
  let owner = window;
  for (const p of parts) {
    if (!owner || typeof owner !== 'object') return;
    if (!(p in owner)) owner[p] = {};
    owner = owner[p];
  }
  try {
    Object.defineProperty(owner, last, {
      configurable: true,
      get: () => { throw new ReferenceError(magic); },
      set: () => {},
    });
  } catch(_) {}
})();"#,
        ),
        template_scriptlet(
            "abort-on-property-write.js",
            &["abort-on-property-write", "aopw", "aopw.js"],
            r#"(() => {
  const chain = '{{1}}';
  if (!chain || chain === ('{' + '{1}}')) return;
  const magic = '__bd_aopw_' + Math.random().toString(36).slice(2);
  const parts = chain.split('.');
  const last = parts.pop();
  let owner = window;
  for (const p of parts) {
    if (!owner || typeof owner !== 'object') return;
    if (!(p in owner)) owner[p] = {};
    owner = owner[p];
  }
  try {
    Object.defineProperty(owner, last, {
      configurable: true,
      get: () => undefined,
      set: () => { throw new ReferenceError(magic); },
    });
  } catch(_) {}
})();"#,
        ),
        template_scriptlet(
            "no-setTimeout-if.js",
            &["no-setTimeout-if", "nostif", "nostif.js"],
            r#"(() => {
  const needle = '{{1}}';
  const delayStr = '{{2}}';
  if (!needle || needle === ('{' + '{1}}')) return;
  const re = needle.startsWith('/') && needle.lastIndexOf('/') > 0
    ? new RegExp(needle.slice(1, needle.lastIndexOf('/')), needle.slice(needle.lastIndexOf('/') + 1))
    : null;
  const targetDelay = delayStr && delayStr !== ('{' + '{2}}') ? parseInt(delayStr, 10) : NaN;
  const orig = window.setTimeout;
  window.setTimeout = new Proxy(orig, {
    apply(target, thisArg, args) {
      const fnStr = typeof args[0] === 'function' ? Function.prototype.toString.call(args[0]) : String(args[0] || '');
      const matched = re ? re.test(fnStr) : fnStr.includes(needle);
      const delayOk = Number.isNaN(targetDelay) || Number(args[1] || 0) === targetDelay;
      if (matched && delayOk) return 0;
      return Reflect.apply(target, thisArg, args);
    }
  });
})();"#,
        ),
        template_scriptlet(
            "no-setInterval-if.js",
            &["no-setInterval-if", "nosiif", "nosiif.js"],
            r#"(() => {
  const needle = '{{1}}';
  const delayStr = '{{2}}';
  if (!needle || needle === ('{' + '{1}}')) return;
  const re = needle.startsWith('/') && needle.lastIndexOf('/') > 0
    ? new RegExp(needle.slice(1, needle.lastIndexOf('/')), needle.slice(needle.lastIndexOf('/') + 1))
    : null;
  const targetDelay = delayStr && delayStr !== ('{' + '{2}}') ? parseInt(delayStr, 10) : NaN;
  const orig = window.setInterval;
  window.setInterval = new Proxy(orig, {
    apply(target, thisArg, args) {
      const fnStr = typeof args[0] === 'function' ? Function.prototype.toString.call(args[0]) : String(args[0] || '');
      const matched = re ? re.test(fnStr) : fnStr.includes(needle);
      const delayOk = Number.isNaN(targetDelay) || Number(args[1] || 0) === targetDelay;
      if (matched && delayOk) return 0;
      return Reflect.apply(target, thisArg, args);
    }
  });
})();"#,
        ),
        template_scriptlet(
            "json-prune.js",
            &["json-prune"],
            r#"(() => {
  const rawPaths = '{{1}}';
  if (!rawPaths || rawPaths === ('{' + '{1}}')) return;
  const rawReq = '{{2}}';
  const reqPaths = rawReq && rawReq !== ('{' + '{2}}')
    ? rawReq.split(/\s+/).filter(Boolean).map(p => p.split('.'))
    : [];
  const paths = rawPaths.split(/\s+/).filter(Boolean).map(p => p.split('.'));
  const leafKeys = paths
    .map(p => p[p.length - 1])
    .filter(k => k && k !== '*' && k !== '[]');
  const hasPath = (obj, parts, idx) => {
    if (!obj || typeof obj !== 'object') return false;
    const key = parts[idx];
    if (idx === parts.length - 1) return key in obj;
    if (key === '*' || key === '[]') {
      const vals = Array.isArray(obj) ? obj : Object.values(obj);
      return vals.some(v => hasPath(v, parts, idx + 1));
    }
    return key in obj && hasPath(obj[key], parts, idx + 1);
  };
  const matchesReq = (obj) => !reqPaths.length || reqPaths.every(rp => hasPath(obj, rp, 0));
  const prune = (obj, parts, idx) => {
    if (!obj || typeof obj !== 'object') return;
    const key = parts[idx];
    if (idx === parts.length - 1) {
      if (key === '*') { for (const k of Object.keys(obj)) delete obj[k]; }
      else { delete obj[key]; }
      return;
    }
    if (key === '*' || key === '[]') {
      const vals = Array.isArray(obj) ? obj : Object.values(obj);
      for (const v of vals) prune(v, parts, idx + 1);
    } else if (key in obj) {
      prune(obj[key], parts, idx + 1);
    }
  };
  const applyPrune = (res) => {
    if (res && typeof res === 'object' && matchesReq(res)) {
      for (const p of paths) { try { prune(res, p, 0); } catch(_) {} }
    }
    return res;
  };
  const origParse = JSON.parse;
  JSON.parse = new Proxy(origParse, {
    apply(target, thisArg, args) {
      const raw = args[0];
      if (typeof raw === 'string' && leafKeys.length === paths.length) {
        let hit = false;
        for (let i = 0; i < leafKeys.length; i++) {
          if (raw.includes(leafKeys[i])) { hit = true; break; }
        }
        if (!hit) return Reflect.apply(target, thisArg, args);
      }
      return applyPrune(Reflect.apply(target, thisArg, args));
    }
  });
  if (typeof Response === 'function' && Response.prototype && Response.prototype.json) {
    const origRespJson = Response.prototype.json;
    Response.prototype.json = new Proxy(origRespJson, {
      apply(target, thisArg, args) {
        return Reflect.apply(target, thisArg, args).then(applyPrune);
      }
    });
  }
})();"#,
        ),
        template_scriptlet(
            "json-prune-objects.js",
            &["json-prune-objects"],
            r#"(() => {
  const rawSpecs = '{{1}}';
  if (!rawSpecs || rawSpecs === ('{' + '{1}}')) return;
  const specs = rawSpecs.split('|').filter(Boolean).map(s => {
    const eq = s.indexOf('=');
    return eq > 0 ? { key: s.slice(0, eq), val: s.slice(eq + 1) } : { key: s, val: null };
  });
  const fastKeys = specs.map(s => s.key);
  const hasMatch = (obj, depth) => {
    if (!obj || typeof obj !== 'object' || depth > 5) return false;
    for (const sp of specs) {
      if (Object.prototype.hasOwnProperty.call(obj, sp.key)) {
        const v = obj[sp.key];
        if (sp.val === null) {
          if (v !== null && v !== undefined && v !== false) return true;
        } else if (String(v) === sp.val) {
          return true;
        }
      }
    }
    if (obj.node && typeof obj.node === 'object' && hasMatch(obj.node, depth + 1)) return true;
    if (obj.story && typeof obj.story === 'object' && hasMatch(obj.story, depth + 1)) return true;
    if (obj.comet_sections && typeof obj.comet_sections === 'object' && hasMatch(obj.comet_sections, depth + 1)) return true;
    if (obj.content && typeof obj.content === 'object' && hasMatch(obj.content, depth + 1)) return true;
    return false;
  };
  const scrub = (val, depth) => {
    if (!val || typeof val !== 'object' || depth > 14) return;
    if (Array.isArray(val)) {
      for (let i = val.length - 1; i >= 0; i--) {
        const item = val[i];
        if (item && typeof item === 'object' && hasMatch(item, 0)) {
          val.splice(i, 1);
        } else {
          scrub(item, depth + 1);
        }
      }
      return;
    }
    for (const k of Object.keys(val)) {
      const child = val[k];
      if (child && typeof child === 'object') scrub(child, depth + 1);
    }
  };
  const origParse = JSON.parse;
  JSON.parse = new Proxy(origParse, {
    apply(target, thisArg, args) {
      const raw = args[0];
      if (typeof raw === 'string' && fastKeys.length) {
        let hit = false;
        for (let i = 0; i < fastKeys.length; i++) {
          if (raw.includes(fastKeys[i])) { hit = true; break; }
        }
        if (!hit) return Reflect.apply(target, thisArg, args);
      }
      const res = Reflect.apply(target, thisArg, args);
      try { scrub(res, 0); } catch (_) {}
      return res;
    }
  });
  if (typeof Response === 'function' && Response.prototype && Response.prototype.json) {
    const origRespJson = Response.prototype.json;
    Response.prototype.json = new Proxy(origRespJson, {
      apply(target, thisArg, args) {
        return Reflect.apply(target, thisArg, args).then(res => {
          try { scrub(res, 0); } catch (_) {}
          return res;
        });
      }
    });
  }
})();"#,
        ),
        template_scriptlet(
            "remove-attr.js",
            &["remove-attr", "ra", "ra.js"],
            r#"(() => {
  const rawAttrs = '{{1}}';
  if (!rawAttrs || rawAttrs === ('{' + '{1}}')) return;
  const attrs = rawAttrs.split('|').filter(Boolean);
  const rawSel = '{{2}}';
  const sel = rawSel && rawSel !== ('{' + '{2}}') ? rawSel : '*';
  if (!attrs.length) return;
  const run = () => {
    const targetSel = sel === '*' ? attrs.map(a => '[' + a + ']').join(',') : sel;
    for (const el of document.querySelectorAll(targetSel)) {
      for (const a of attrs) el.removeAttribute(a);
    }
  };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', run, { once: true });
  else run();
})();"#,
        ),
        template_scriptlet(
            "remove-class.js",
            &["remove-class", "rc", "rc.js"],
            r#"(() => {
  const rawClasses = '{{1}}';
  if (!rawClasses || rawClasses === ('{' + '{1}}')) return;
  const classes = rawClasses.split('|').filter(Boolean);
  const rawSel = '{{2}}';
  const sel = rawSel && rawSel !== ('{' + '{2}}') ? rawSel : '';
  if (!classes.length) return;
  const run = () => {
    const targetSel = sel || classes.map(c => '.' + CSS.escape(c)).join(',');
    for (const el of document.querySelectorAll(targetSel)) {
      for (const c of classes) el.classList.remove(c);
    }
  };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', run, { once: true });
  else run();
})();"#,
        ),
        template_scriptlet(
            "no-window-open-if.js",
            &["no-window-open-if", "nowoif", "nowoif.js"],
            r#"(() => {
  const needle = '{{1}}';
  const hasNeedle = Boolean(needle && needle !== ('{' + '{1}}'));
  const re = hasNeedle && needle.startsWith('/') && needle.lastIndexOf('/') > 0
    ? new RegExp(needle.slice(1, needle.lastIndexOf('/')), needle.slice(needle.lastIndexOf('/') + 1))
    : null;
  const orig = window.open;
  window.open = new Proxy(orig, {
    apply(target, thisArg, args) {
      const url = String(args[0] || '');
      const matched = !hasNeedle ? true : (re ? re.test(url) : url.includes(needle));
      if (matched) return null;
      return Reflect.apply(target, thisArg, args);
    }
  });
})();"#,
        ),
    ]
}

/// Action decided by the adblock engine for an intercepted CDP request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdblockAction {
    Allow,
    Block,
    Redirect { mime: String, body_b64: String },
    RewriteUrl { new_url: String },
}

/// Cosmetic filtering plan computed for a document URL.
#[derive(Debug, Clone)]
pub struct CosmeticPlan {
    /// CSS rules to inject immediately (domain-specific + complex generic + `:style(...)` rules).
    pub css: String,
    /// JavaScript scriptlets (`##+js(...)`) to evaluate before page scripts run.
    pub scriptlet_js: String,
    /// If true, skip generic class/id DOM hiding on this page (`$generichide`).
    pub generichide: bool,
    /// Generic cosmetic selectors explicitly excepted on this page (`#@#`).
    pub exceptions: HashSet<String>,
}

impl CosmeticPlan {
    pub fn has_pre_dom_payload(&self) -> bool {
        !self.css.is_empty() || !self.scriptlet_js.is_empty()
    }
}

/// Lock-free per-tab / per-engine adblock telemetry counters.
#[derive(Debug, Default)]
pub struct AdblockStats {
    pub checked: AtomicU64,
    pub blocked: AtomicU64,
    pub redirected: AtomicU64,
    pub rewritten: AtomicU64,
    pub cosmetic_injected: AtomicU64,
}

impl AdblockStats {
    pub fn snapshot(&self) -> Value {
        json!({
            "checked": self.checked.load(Ordering::Relaxed),
            "blocked": self.blocked.load(Ordering::Relaxed),
            "redirected": self.redirected.load(Ordering::Relaxed),
            "rewritten": self.rewritten.load(Ordering::Relaxed),
            "cosmetic_injected": self.cosmetic_injected.load(Ordering::Relaxed),
        })
    }

    pub fn reset(&self) {
        self.checked.store(0, Ordering::Relaxed);
        self.blocked.store(0, Ordering::Relaxed);
        self.redirected.store(0, Ordering::Relaxed);
        self.rewritten.store(0, Ordering::Relaxed);
        self.cosmetic_injected.store(0, Ordering::Relaxed);
    }
}

/// Thread-safe compiled Rust adblock engine (`Send + Sync`, shared across tabs/contexts/OOPIFs).
pub struct AdblockEngine {
    engine: Engine,
    rule_count: usize,
    stats: AdblockStats,
}

static DEFAULT_ENGINE: OnceLock<Arc<AdblockEngine>> = OnceLock::new();

impl AdblockEngine {
    /// Returns the cached built-in default adblock engine (instant after first call).
    pub fn default_engine() -> Arc<Self> {
        Arc::clone(DEFAULT_ENGINE.get_or_init(|| {
            Arc::new(Self::from_filter_texts(&[], true))
        }))
    }

    /// Compiles an `AdblockEngine` from one or more EasyList/uBO filter text blobs or individual rule lines.
    pub fn from_filter_texts(texts: &[String], include_defaults: bool) -> Self {
        let mut filter_set = FilterSet::new(false);
        let mut rule_count = 0usize;
        let opts = ParseOptions::default();

        if include_defaults {
            rule_count += count_rule_lines(DEFAULT_FILTER_LIST);
            filter_set.add_filter_list(DEFAULT_FILTER_LIST.to_string(), opts);
        }
        for txt in texts {
            rule_count += count_rule_lines(txt);
            filter_set.add_filter_list(txt.clone(), opts);
        }

        let mut engine = Engine::new_with_filter_set(filter_set);
        engine.use_resources(default_resources());

        Self {
            engine,
            rule_count,
            stats: AdblockStats::default(),
        }
    }

    /// Loads an `AdblockEngine` from text filter list files (`.txt`) and/or a compiled binary snapshot (`.dat`).
    /// If a single `.dat` snapshot is passed with `include_defaults == false`, it is deserialized directly in milliseconds.
    pub fn from_files(paths: &[String], include_defaults: bool) -> DriverResult<Self> {
        if paths.len() == 1 && !include_defaults {
            let p = Path::new(&paths[0]);
            if p.extension().and_then(|e| e.to_str()).map(|s| s.eq_ignore_ascii_case("dat")).unwrap_or(false) {
                let bytes = std::fs::read(p).map_err(|e| {
                    DriverError::Io(format!("Lỗi đọc adblock snapshot '{}': {}", paths[0], e))
                })?;
                return Self::from_snapshot(&bytes);
            }
        }

        let mut texts = Vec::with_capacity(paths.len());
        for path in paths {
            let p = Path::new(path);
            let raw = std::fs::read(p).map_err(|e| {
                DriverError::Io(format!("Lỗi đọc filter list '{}': {}", path, e))
            })?;
            if p.extension().and_then(|e| e.to_str()).map(|s| s.eq_ignore_ascii_case("dat")).unwrap_or(false) {
                if paths.len() == 1 && !include_defaults {
                    return Self::from_snapshot(&raw);
                }
                return Err(DriverError::InvalidInput(format!(
                    "Snapshot nhị phân '{}' phải được nạp riêng với include_defaults=False",
                    path
                )));
            }
            let text = String::from_utf8(raw).map_err(|e| {
                DriverError::InvalidInput(format!("Filter list '{}' không phải UTF-8: {}", path, e))
            })?;
            texts.push(text);
        }
        Ok(Self::from_filter_texts(&texts, include_defaults))
    }

    /// Deserializes a pre-compiled binary `.dat` snapshot created by `to_snapshot()`.
    pub fn from_snapshot(bytes: &[u8]) -> DriverResult<Self> {
        let mut engine = Engine::default();
        engine.deserialize(bytes).map_err(|e| {
            DriverError::InvalidInput(format!("Snapshot adblock hỏng hoặc không tương thích: {:?}", e))
        })?;
        engine.use_resources(default_resources());
        Ok(Self {
            engine,
            rule_count: 0,
            stats: AdblockStats::default(),
        })
    }

    /// Serializes the compiled engine into a fast binary `.dat` buffer.
    pub fn to_snapshot(&self) -> Vec<u8> {
        self.engine.serialize()
    }

    /// Atomically writes the compiled binary `.dat` snapshot to disk (safe under concurrent threads/processes)
    /// and returns the byte count.
    pub fn save_snapshot(&self, path: &str) -> DriverResult<usize> {
        static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
        let bytes = self.to_snapshot();
        let len = bytes.len();
        let target = Path::new(path);
        if let Some(parent) = target.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    DriverError::Io(format!("Không tạo được thư mục cho '{}': {}", path, e))
                })?;
            }
        }
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let tmp_path = format!("{}.tmp.{}.{}", path, pid, seq);
        std::fs::write(&tmp_path, &bytes).map_err(|e| {
            let _ = std::fs::remove_file(&tmp_path);
            DriverError::Io(format!("Lỗi ghi adblock snapshot tạm '{}': {}", tmp_path, e))
        })?;
        // Atomic rename (with short retry on Windows if another reader/writer holds a transient handle)
        let mut last_err = None;
        for attempt in 0..8 {
            match std::fs::rename(&tmp_path, target) {
                Ok(()) => return Ok(len),
                Err(e) => {
                    last_err = Some(e);
                    if attempt < 7 {
                        std::thread::sleep(std::time::Duration::from_millis(10 * (attempt + 1)));
                    }
                }
            }
        }
        let _ = std::fs::remove_file(&tmp_path);
        Err(DriverError::Io(format!(
            "Lỗi ghi atomic adblock snapshot '{}': {}",
            path,
            last_err.unwrap()
        )))
    }

    pub fn rule_count(&self) -> usize {
        self.rule_count
    }

    pub fn stats(&self) -> Value {
        self.stats.snapshot()
    }

    pub fn reset_stats(&self) {
        self.stats.reset();
    }

    /// Evaluates a single network request against the compiled engine.
    pub fn check_request(
        &self,
        url: &str,
        source_url: &str,
        cdp_resource_type: &str,
        method: &str,
        surrogates: bool,
    ) -> AdblockAction {
        // Never block non-network schemes (data:, blob:, about:, chrome:, chrome-extension:)
        if !(url.starts_with("http://")
            || url.starts_with("https://")
            || url.starts_with("ws://")
            || url.starts_with("wss://"))
        {
            return AdblockAction::Allow;
        }

        let req_type = map_cdp_resource_type(cdp_resource_type);
        let eff_source = if source_url.is_empty() { url } else { source_url };
        let Ok(req) = Request::new(url, eff_source, req_type, method) else {
            return AdblockAction::Allow;
        };

        self.stats.checked.fetch_add(1, Ordering::Relaxed);
        let res = self.engine.check_network_request(&req);

        if res.should_block() {
            if surrogates {
                if let Some(ref data_uri) = res.redirect {
                    if let Some((mime, body_b64)) = parse_data_uri(data_uri) {
                        self.stats.redirected.fetch_add(1, Ordering::Relaxed);
                        return AdblockAction::Redirect { mime, body_b64 };
                    }
                }
            }
            self.stats.blocked.fetch_add(1, Ordering::Relaxed);
            return AdblockAction::Block;
        }

        if let Some(new_url) = res.rewritten_url {
            if new_url != url {
                self.stats.rewritten.fetch_add(1, Ordering::Relaxed);
                return AdblockAction::RewriteUrl { new_url };
            }
        }

        AdblockAction::Allow
    }

    /// Computes domain-specific cosmetic CSS rules and scriptlets for `url`.
    pub fn cosmetic_for_url(&self, url: &str) -> CosmeticPlan {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return CosmeticPlan {
                css: String::new(),
                scriptlet_js: String::new(),
                generichide: true,
                exceptions: HashSet::new(),
            };
        }
        let res = self.engine.url_cosmetic_resources(url);
        let mut css_parts: Vec<String> = Vec::new();

        if !res.hide_selectors.is_empty() {
            let mut sels: Vec<&str> = res.hide_selectors.iter().map(String::as_str).collect();
            sels.sort_unstable();
            // Chunk selector lists so one invalid selector cannot invalidate the whole stylesheet
            for chunk in sels.chunks(32) {
                css_parts.push(format!("{}{{display:none!important;}}", chunk.join(",")));
            }
        }

        for raw in &res.procedural_actions {
            if let Ok(parsed) = serde_json::from_str::<ProceduralOrActionFilter>(raw) {
                if let Some((sel, style)) = parsed.as_css() {
                    css_parts.push(format!("{}{{{}}}", sel, style));
                }
            }
        }

        CosmeticPlan {
            css: css_parts.join("\n"),
            scriptlet_js: res.injected_script,
            generichide: res.generichide,
            exceptions: res.exceptions,
        }
    }

    /// Computes generic class/id hiding CSS for elements currently present on a page.
    pub fn generic_hide_css(
        &self,
        classes: &[String],
        ids: &[String],
        exceptions: &HashSet<String>,
    ) -> Option<String> {
        let selectors = self.engine.hidden_class_id_selectors(classes, ids, exceptions);
        if selectors.is_empty() {
            return None;
        }
        let mut unique: Vec<String> = selectors;
        unique.sort();
        unique.dedup();
        let mut out = String::new();
        for chunk in unique.chunks(32) {
            out.push_str(&chunk.join(","));
            out.push_str("{display:none!important;}\n");
        }
        Some(out)
    }

    pub fn record_cosmetic_injection(&self) {
        self.stats.cosmetic_injected.fetch_add(1, Ordering::Relaxed);
    }
}

/// Active adblock configuration attached to a Browser, BrowserContext, or Tab.
#[derive(Clone)]
pub struct AdblockConfig {
    pub engine: Arc<AdblockEngine>,
    pub cosmetic: bool,
    pub surrogates: bool,
    /// When `false` (default), `Fetch.enable` excludes `XHR`/`Fetch` to avoid Chromium's
    /// `DevToolsURLLoaderInterceptor` stall on streaming POST APIs (e.g. YouTube Shorts),
    /// while still blocking scripts, subdocuments, images, media, styles, pings, and surrogates.
    pub intercept_xhr: bool,
    pub allow_domains: Arc<HashSet<String>>,
    /// Per-tab (or direct) stats counter.
    pub stats: Arc<AdblockStats>,
    /// Optional parent (browser-scoped) stats counter so `browser.adblock_stats()` is isolated per Browser instance.
    pub parent_stats: Option<Arc<AdblockStats>>,
}

impl AdblockConfig {
    pub fn new(
        engine: Arc<AdblockEngine>,
        cosmetic: bool,
        surrogates: bool,
        allow_domains: Vec<String>,
    ) -> Self {
        let normalized: HashSet<String> = allow_domains
            .into_iter()
            .map(|d| d.trim().trim_start_matches('.').to_ascii_lowercase())
            .filter(|d| !d.is_empty())
            .collect();
        Self {
            engine,
            cosmetic,
            surrogates,
            intercept_xhr: false,
            allow_domains: Arc::new(normalized),
            stats: Arc::new(AdblockStats::default()),
            parent_stats: None,
        }
    }

    pub fn with_intercept_xhr(mut self, intercept_xhr: bool) -> Self {
        self.intercept_xhr = intercept_xhr;
        self
    }

    pub fn default_config() -> Self {
        Self::new(AdblockEngine::default_engine(), true, true, Vec::new())
    }

    /// Binds a browser-scoped stats accumulator to this config.
    pub fn with_parent_stats(mut self, parent: Arc<AdblockStats>) -> Self {
        self.parent_stats = Some(parent);
        self
    }

    /// Clones the config with a fresh per-tab stats counter while preserving the shared engine and browser accumulator.
    pub fn for_tab(&self) -> Self {
        Self {
            engine: Arc::clone(&self.engine),
            cosmetic: self.cosmetic,
            surrogates: self.surrogates,
            intercept_xhr: self.intercept_xhr,
            allow_domains: Arc::clone(&self.allow_domains),
            stats: Arc::new(AdblockStats::default()),
            parent_stats: self.parent_stats.clone(),
        }
    }

    pub fn is_domain_allowed(&self, url: &str) -> bool {
        if self.allow_domains.is_empty() {
            return false;
        }
        let Some(raw_host) = extract_host(url) else {
            return false;
        };
        let host = raw_host.to_ascii_lowercase();
        if self.allow_domains.contains(&host) {
            return true;
        }
        // Suffix match: allowing "example.com" also allows "sub.example.com"
        let mut rest = host.as_str();
        while let Some((_, tail)) = rest.split_once('.') {
            if self.allow_domains.contains(tail) {
                return true;
            }
            rest = tail;
        }
        false
    }

    pub fn check_cdp_request(
        &self,
        url: &str,
        source_url: &str,
        cdp_resource_type: &str,
        method: &str,
    ) -> AdblockAction {
        if !source_url.is_empty() && self.is_domain_allowed(source_url) {
            return AdblockAction::Allow;
        }
        if cdp_resource_type.eq_ignore_ascii_case("Document") && self.is_domain_allowed(url) {
            return AdblockAction::Allow;
        }
        self.stats.checked.fetch_add(1, Ordering::Relaxed);
        if let Some(ref p) = self.parent_stats {
            p.checked.fetch_add(1, Ordering::Relaxed);
        }
        let action = self.engine.check_request(
            url,
            source_url,
            cdp_resource_type,
            method,
            self.surrogates,
        );
        match &action {
            AdblockAction::Block => {
                self.stats.blocked.fetch_add(1, Ordering::Relaxed);
                if let Some(ref p) = self.parent_stats {
                    p.blocked.fetch_add(1, Ordering::Relaxed);
                }
            }
            AdblockAction::Redirect { .. } => {
                self.stats.redirected.fetch_add(1, Ordering::Relaxed);
                if let Some(ref p) = self.parent_stats {
                    p.redirected.fetch_add(1, Ordering::Relaxed);
                }
            }
            AdblockAction::RewriteUrl { .. } => {
                self.stats.rewritten.fetch_add(1, Ordering::Relaxed);
                if let Some(ref p) = self.parent_stats {
                    p.rewritten.fetch_add(1, Ordering::Relaxed);
                }
            }
            AdblockAction::Allow => {}
        }
        action
    }

    pub fn record_cosmetic(&self) {
        self.stats.cosmetic_injected.fetch_add(1, Ordering::Relaxed);
        if let Some(ref p) = self.parent_stats {
            p.cosmetic_injected.fetch_add(1, Ordering::Relaxed);
        }
        self.engine.record_cosmetic_injection();
    }
}

/// Maps Chrome DevTools Protocol `Network.ResourceType` strings into `adblock-rust` request types.
pub fn map_cdp_resource_type(cdp_type: &str) -> &'static str {
    match cdp_type {
        "Document" => "document",
        "Stylesheet" => "stylesheet",
        "Image" => "image",
        "Media" => "media",
        "Font" => "font",
        "Script" => "script",
        "XHR" | "Fetch" => "xmlhttprequest",
        "EventSource" => "xmlhttprequest",
        "WebSocket" => "websocket",
        "Ping" | "Beacon" => "ping",
        "SubDocument" | "Iframe" => "subdocument",
        "CSPViolationReport" => "csp_report",
        "Object" => "object",
        _ => "other",
    }
}

/// Parses `data:<mime>;base64,<b64>` returned by `adblock::Engine` redirect resources.
pub fn parse_data_uri(uri: &str) -> Option<(String, String)> {
    let rest = uri.strip_prefix("data:")?;
    let (mime, b64) = rest.split_once(";base64,")?;
    let clean_mime = if mime.is_empty() {
        "application/octet-stream"
    } else {
        mime
    };
    Some((clean_mime.to_string(), b64.to_string()))
}

/// Builds stealthy JS that injects a CSS stylesheet via `document.adoptedStyleSheets`
/// (zero DOM node mutation in modern Chromium) with safe `<style>` fallback.
pub fn build_css_injector_js(css: &str) -> String {
    let css_json = serde_json::to_string(css).unwrap_or_else(|_| "\"\"".to_string());
    format!(
        r#"(() => {{
  const css = {css_json};
  if (!css) return;
  const apply = () => {{
    try {{
      if (typeof CSSStyleSheet === 'function' && 'adoptedStyleSheets' in document) {{
        const sheet = new CSSStyleSheet();
        sheet.replaceSync(css);
        document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
        return;
      }}
    }} catch (_) {{}}
    try {{
      const root = document.head || document.documentElement;
      if (root) {{
        const st = document.createElement('style');
        st.textContent = css;
        root.appendChild(st);
      }}
    }} catch (_) {{}}
  }};
  if (document.documentElement) apply();
  else document.addEventListener('DOMContentLoaded', apply, {{ once: true }});
}})();"#
    )
}

/// Builds a combined pre-document injection script (scriptlets + domain CSS) scoped to `target_host`.
pub fn build_pre_doc_cosmetic_js(target_url: &str, plan: &CosmeticPlan) -> String {
    let host = extract_host(target_url).unwrap_or("").to_ascii_lowercase();
    let host_json = serde_json::to_string(&host).unwrap_or_else(|_| "\"\"".to_string());
    let mut body = String::new();
    if !plan.scriptlet_js.is_empty() {
        body.push_str(&plan.scriptlet_js);
        body.push('\n');
    }
    if !plan.css.is_empty() {
        body.push_str(&build_css_injector_js(&plan.css));
        body.push('\n');
    }
    if host.is_empty() {
        return body;
    }
    format!(
        "(() => {{\n  if (location.hostname.toLowerCase() !== {host_json}) return;\n{body}}})();"
    )
}

/// JS expression that extracts unique CSS class names and element IDs from the live document
/// (read-only, zero DOM mutations, no `Runtime.enable` required).
pub const COLLECT_CLASSES_IDS_JS: &str = r#"(() => {
  const classes = new Set();
  const ids = new Set();
  const all = document.getElementsByTagName('*');
  const limit = Math.min(all.length, 4000);
  for (let i = 0; i < limit; i++) {
    const el = all[i];
    if (el.id) ids.add(el.id);
    const cl = el.classList;
    if (cl && cl.length) {
      for (let j = 0; j < cl.length; j++) classes.add(cl[j]);
    }
  }
  return { classes: Array.from(classes), ids: Array.from(ids) };
})()"#;

fn count_rule_lines(text: &str) -> usize {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('!') && !l.starts_with('['))
        .count()
}

pub fn extract_host(url: &str) -> Option<&str> {
    let after_scheme = url.split("://").nth(1)?;
    let authority = after_scheme.split(['/', '?', '#']).next()?;
    let hostport = authority.rsplit('@').next()?;
    if hostport.starts_with('[') {
        hostport.split(']').next().map(|s| s.trim_start_matches('['))
    } else {
        let host = hostport.split(':').next()?;
        if host.is_empty() { None } else { Some(host) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_engine_blocks_ads_and_redirects_surrogates() {
        let eng = AdblockEngine::default_engine();
        // Hard block third-party ad network
        assert_eq!(
            eng.check_request(
                "https://ad.doubleclick.net/ddm/ad/123",
                "https://news.example.com/",
                "Script",
                "GET",
                true,
            ),
            AdblockAction::Block
        );

        // Surrogate redirect for adsbygoogle.js
        let res = eng.check_request(
            "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
            "https://blog.example.com/",
            "Script",
            "GET",
            true,
        );
        match res {
            AdblockAction::Redirect { mime, body_b64 } => {
                assert_eq!(mime, "application/javascript");
                let decoded = String::from_utf8(BASE64_STANDARD.decode(body_b64).unwrap()).unwrap();
                assert!(decoded.contains("adsbygoogle"));
            }
            other => panic!("expected Redirect, got {:?}", other),
        }

        // First-party normal content allowed
        assert_eq!(
            eng.check_request(
                "https://news.example.com/static/app.js",
                "https://news.example.com/",
                "Script",
                "GET",
                true,
            ),
            AdblockAction::Allow
        );
    }

    #[test]
    fn custom_rules_support_exceptions_removeparam_cosmetic_and_scriptlets() {
        let rules = vec![
            "||ads.local^".to_string(),
            "@@||ads.local/allowed.js$script".to_string(),
            "||shop.example.com^$removeparam=utm_source".to_string(),
            "example.com##.promo-banner".to_string(),
            "example.com##+js(set-constant, window.__adBlocked, true)".to_string(),
            "##.generic-ad-slot".to_string(),
        ];
        let eng = AdblockEngine::from_filter_texts(&rules, false);

        assert_eq!(
            eng.check_request("https://ads.local/banner.js", "https://example.com/", "Script", "GET", true),
            AdblockAction::Block
        );
        assert_eq!(
            eng.check_request("https://ads.local/allowed.js", "https://example.com/", "Script", "GET", true),
            AdblockAction::Allow
        );
        assert_eq!(
            eng.check_request(
                "https://shop.example.com/item?id=1&utm_source=fb",
                "https://shop.example.com/",
                "Document",
                "GET",
                true,
            ),
            AdblockAction::RewriteUrl {
                new_url: "https://shop.example.com/item?id=1".to_string()
            }
        );

        let plan = eng.cosmetic_for_url("https://example.com/page");
        assert!(plan.css.contains(".promo-banner"));
        assert!(plan.scriptlet_js.contains("__adBlocked"));

        let gen = eng
            .generic_hide_css(&["generic-ad-slot".to_string()], &[], &plan.exceptions)
            .expect("expected generic selector");
        assert!(gen.contains(".generic-ad-slot"));
    }

    #[test]
    fn snapshot_roundtrip_preserves_blocking() {
        let eng = AdblockEngine::from_filter_texts(&["||tracker.test^".to_string()], false);
        let bytes = eng.to_snapshot();
        assert!(!bytes.is_empty());

        let loaded = AdblockEngine::from_snapshot(&bytes).expect("deserialize snapshot");
        assert_eq!(
            loaded.check_request("https://tracker.test/p.gif", "https://site.test/", "Image", "GET", true),
            AdblockAction::Block
        );
    }

    #[test]
    fn allow_domains_bypasses_subdomains() {
        let cfg = AdblockConfig::new(
            AdblockEngine::default_engine(),
            true,
            true,
            vec!["trusted.org".to_string()],
        );
        assert!(cfg.is_domain_allowed("https://trusted.org/a"));
        assert!(cfg.is_domain_allowed("https://app.trusted.org/a"));
        assert!(!cfg.is_domain_allowed("https://untrusted.org/a"));
        assert_eq!(
            cfg.check_cdp_request(
                "https://ad.doubleclick.net/x",
                "https://app.trusted.org/",
                "Script",
                "GET",
            ),
            AdblockAction::Allow
        );
    }
}
