// Barq Download — Floating IDM-style video download pill (lightweight, non-blocking)
(async () => {
  if (window.top !== window) return;

  const VIDEO_DOMAINS = [
    "youtube.com",
    "youtu.be",
    "tiktok.com",
    "instagram.com",
    "facebook.com",
    "fb.watch",
    "x.com",
    "twitter.com",
    "vimeo.com",
    "dailymotion.com",
    "twitch.tv"
  ];

  let settings = { videoButton: true, defaultQuality: "best" };
  try {
    const res = await chrome.runtime.sendMessage({ type: "BARQ_GET_SETTINGS" });
    if (res) settings = { ...settings, ...res };
  } catch {
    return;
  }
  if (!settings.videoButton) return;

  let pillHost = null;

  function isVideoPage() {
    const host = location.hostname.toLowerCase();
    if (VIDEO_DOMAINS.some((d) => host === d || host.endsWith("." + d))) {
      return document.querySelector("video") !== null || location.pathname.includes("/watch") || location.pathname.includes("/shorts") || location.pathname.includes("/reel") || location.pathname.includes("/video");
    }
    const vids = document.querySelectorAll("video");
    for (const v of vids) {
      const r = v.getBoundingClientRect();
      if (r.width >= 240 && r.height >= 140) return true;
    }
    return false;
  }

  function createPill() {
    if (pillHost) return;
    pillHost = document.createElement("div");
    pillHost.id = "barq-download-floating-host";
    const shadow = pillHost.attachShadow({ mode: "closed" });

    shadow.innerHTML = `
      <style>
        .barq-wrap {
          position: fixed;
          top: 76px;
          left: 18px;
          z-index: 2147483646;
          font-family: "Segoe UI", Tahoma, sans-serif;
          direction: rtl;
          display: flex;
          flex-direction: column;
          align-items: flex-start;
          gap: 6px;
        }
        .barq-btn {
          display: flex;
          align-items: center;
          gap: 8px;
          background: rgba(16, 24, 38, 0.92);
          color: #f1f5f9;
          border: 1px solid rgba(103, 200, 249, 0.45);
          border-radius: 10px;
          padding: 7px 13px;
          font-size: 13px;
          font-weight: 600;
          cursor: pointer;
          box-shadow: 0 8px 24px rgba(0, 0, 0, 0.38);
          backdrop-filter: blur(10px);
          transition: transform 0.14s ease, background 0.14s ease;
        }
        .barq-btn:hover {
          background: rgba(24, 36, 56, 0.98);
          transform: translateY(-1px);
        }
        .barq-bolt {
          color: #67c8f9;
          font-size: 15px;
        }
        .barq-close {
          margin-right: 4px;
          opacity: 0.65;
          font-size: 13px;
          padding: 0 4px;
        }
        .barq-close:hover { opacity: 1; color: #f87171; }
        .barq-menu {
          display: none;
          flex-direction: column;
          gap: 4px;
          background: rgba(16, 24, 38, 0.96);
          border: 1px solid rgba(103, 200, 249, 0.35);
          border-radius: 10px;
          padding: 6px;
          min-width: 170px;
          box-shadow: 0 10px 28px rgba(0, 0, 0, 0.45);
        }
        .barq-menu.open { display: flex; }
        .barq-opt {
          background: transparent;
          border: none;
          color: #e2e8f0;
          text-align: right;
          padding: 6px 10px;
          border-radius: 7px;
          font-size: 12.5px;
          cursor: pointer;
        }
        .barq-opt:hover {
          background: rgba(103, 200, 249, 0.18);
          color: #67c8f9;
        }
      </style>
      <div class="barq-wrap">
        <div class="barq-btn" id="mainBtn">
          <span class="barq-bolt">⚡</span>
          <span id="btnText">تحميل عبر برق داونلود</span>
          <span class="barq-close" id="closeBtn" title="إخفاء">✕</span>
        </div>
        <div class="barq-menu" id="qMenu">
          <button class="barq-opt" data-q="best">🎬 أفضل جودة (تلقائي)</button>
          <button class="barq-opt" data-q="1080">📺 جودة عالية 1080p HD</button>
          <button class="barq-opt" data-q="720">📱 جودة متوسطة 720p</button>
          <button class="barq-opt" data-q="audio">🎵 تحميل الصوت فقط MP3</button>
        </div>
      </div>
    `;

    const mainBtn = shadow.getElementById("mainBtn");
    const closeBtn = shadow.getElementById("closeBtn");
    const menu = shadow.getElementById("qMenu");
    const btnText = shadow.getElementById("btnText");

    closeBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      pillHost.remove();
      pillHost = null;
    });

    mainBtn.addEventListener("click", () => {
      menu.classList.toggle("open");
    });

    shadow.querySelectorAll(".barq-opt").forEach((opt) => {
      opt.addEventListener("click", async () => {
        const quality = opt.getAttribute("data-q") || "best";
        menu.classList.remove("open");
        btnText.textContent = "جاري الإرسال...";
        const res = await chrome.runtime.sendMessage({
          type: "BARQ_DOWNLOAD",
          url: location.href,
          kind: "video",
          quality
        });
        btnText.textContent = res?.ok ? "✓ بدأ التحميل في Barq Files" : "⚠ شغّل Barq Files أولاً";
        setTimeout(() => {
          btnText.textContent = "تحميل عبر برق داونلود";
        }, 2800);
      });
    });

    document.documentElement.appendChild(pillHost);
  }

  function check() {
    if (isVideoPage()) {
      createPill();
    } else if (pillHost) {
      pillHost.remove();
      pillHost = null;
    }
  }

  check();
  const observer = new MutationObserver(() => {
    requestAnimationFrame(check);
  });
  observer.observe(document.documentElement, { childList: true, subtree: true });
})();
