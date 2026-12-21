// Barq Download — Manifest V3 Service Worker (ephemeral-safe, async/await)
const BRIDGE = "http://127.0.0.1:16899";
const DEFAULTS = {
  autoCapture: true,
  videoButton: true,
  defaultQuality: "best"
};

async function getSettings() {
  const stored = await chrome.storage.local.get(DEFAULTS);
  return { ...DEFAULTS, ...stored };
}

async function pingBridge() {
  try {
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), 900);
    const res = await fetch(`${BRIDGE}/api/ping`, { signal: controller.signal });
    clearTimeout(timer);
    if (!res.ok) return { ok: false };
    return await res.json();
  } catch {
    return { ok: false };
  }
}

async function getCookieHeader(url) {
  try {
    const cookies = await chrome.cookies.getAll({ url });
    if (!cookies || cookies.length === 0) return "";
    return cookies.map((c) => `${c.name}=${c.value}`).join("; ");
  } catch {
    return "";
  }
}

async function sendToBarq({ url, filename = "", referer = "", kind = "file", quality = "best" }) {
  const cookie = await getCookieHeader(url);
  const res = await fetch(`${BRIDGE}/api/download`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      url,
      filename,
      referer,
      userAgent: navigator.userAgent,
      cookie,
      kind,
      quality
    })
  });
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  return await res.json();
}

async function notify(title, message) {
  try {
    await chrome.notifications.create({
      type: "basic",
      iconUrl: "icons/icon-128.png",
      title,
      message
    });
  } catch {
    // Notifications may be disabled by the user
  }
}

function setupContextMenus() {
  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({
      id: "barq-dl-link",
      title: "⚡ تحميل الرابط عبر برق داونلود",
      contexts: ["link", "video", "audio", "image"]
    });
    chrome.contextMenus.create({
      id: "barq-dl-page-video",
      title: "⚡ تحميل فيديو هذه الصفحة عبر برق داونلود",
      contexts: ["page"]
    });
  });
}

chrome.runtime.onInstalled.addListener(() => {
  setupContextMenus();
});

chrome.runtime.onStartup.addListener(() => {
  setupContextMenus();
});

// Intercept browser downloads automatically when Barq Files is running
chrome.downloads.onCreated.addListener(async (item) => {
  try {
    const url = item.finalUrl || item.url || "";
    if (!url.startsWith("http://") && !url.startsWith("https://")) return;

    const settings = await getSettings();
    if (!settings.autoCapture) return;

    const status = await pingBridge();
    if (!status.ok) return;

    // Cancel browser's slow built-in download and hand off to Barq Download
    await chrome.downloads.cancel(item.id);
    try {
      await chrome.downloads.erase({ id: item.id });
    } catch {
      // Ignore if already erased
    }

    const rawName = item.filename ? item.filename.split(/[\\/]/).pop() : "";
    await sendToBarq({
      url,
      filename: rawName,
      referer: item.referrer || "",
      kind: "file",
      quality: settings.defaultQuality
    });
    await notify("برق داونلود — Barq Download", `بدأ التحميل السريع: ${rawName || url}`);
  } catch {
    // Fall back silently to normal browser download if anything fails
  }
});

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  const settings = await getSettings();
  const targetUrl = info.linkUrl || info.srcUrl || info.pageUrl || tab?.url || "";
  if (!targetUrl.startsWith("http://") && !targetUrl.startsWith("https://")) return;

  const isVideo = info.menuItemId === "barq-dl-page-video" || info.mediaType === "video";
  try {
    await sendToBarq({
      url: targetUrl,
      referer: tab?.url || "",
      kind: isVideo ? "video" : "file",
      quality: settings.defaultQuality
    });
    await notify("برق داونلود — Barq Download", "تم إرسال الرابط إلى برق داونلود بنجاح!");
  } catch {
    await notify("برق داونلود غير متصل", "تأكد من تشغيل تطبيق Barq Files على جهازك.");
  }
});

chrome.runtime.onMessage.addListener((message, sender, sendResponse) => {
  (async () => {
    try {
      if (message.type === "BARQ_PING") {
        const res = await pingBridge();
        sendResponse(res);
      } else if (message.type === "BARQ_DOWNLOAD") {
        const settings = await getSettings();
        const res = await sendToBarq({
          url: message.url,
          filename: message.filename || "",
          referer: message.referer || sender?.tab?.url || "",
          kind: message.kind || "video",
          quality: message.quality || settings.defaultQuality
        });
        await notify("برق داونلود — Barq Download", "تم بدء التحميل داخل Barq Files!");
        sendResponse({ ok: true, data: res });
      } else if (message.type === "BARQ_GET_SETTINGS") {
        sendResponse(await getSettings());
      } else if (message.type === "BARQ_SET_SETTINGS") {
        await chrome.storage.local.set(message.settings || {});
        sendResponse({ ok: true });
      }
    } catch (err) {
      sendResponse({ ok: false, error: String(err) });
    }
  })();
  return true;
});
