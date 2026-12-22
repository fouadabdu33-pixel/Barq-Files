// Barq Download — IDM-style video download pill anchored INSIDE the video frame (bottom-right)
(async () => {
  if (window.top !== window) return;

  let settings = { videoButton: true, defaultQuality: "best" };
  try {
    const res = await chrome.runtime.sendMessage({ type: "BARQ_GET_SETTINGS" });
    if (res) settings = { ...settings, ...res };
  } catch {
    return;
  }
  if (!settings.videoButton) return;

  let pillHost = null;
  let wrapEl = null;
  let dismissedForUrl = null;

  function findActiveVideo() {
    const host = location.hostname.toLowerCase();
    // On YouTube, ONLY show on actual watch/shorts pages (never on homepage feed!)
    if (host.includes("youtube.com")) {
      const isWatch = location.pathname.startsWith("/watch") || location.pathname.startsWith("/shorts/");
      if (!isWatch) return null;
      const ytPlayer = document.querySelector("#movie_player video, ytd-reel-video-renderer[is-active] video");
      if (ytPlayer) {
        const r = ytPlayer.getBoundingClientRect();
        if (r.width >= 240 && r.height >= 150 && r.bottom > 60 && r.top < window.innerHeight) {
          return ytPlayer;
        }
      }
      return null;
    }

    // Other sites: find the largest visible <video> currently on screen
    let best = null;
    let bestArea = 0;
    for (const v of document.querySelectorAll("video")) {
      const r = v.getBoundingClientRect();
      if (r.width >= 260 && r.height >= 160 && r.bottom > 60 && r.top < window.innerHeight && r.right > 60 && r.left < window.innerWidth) {
        const area = r.width * r.height;
        if (area > bestArea) {
          bestArea = area;
          best = v;
        }
      }
    }
    return best;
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
          z-index: 2147483646;
          font-family: "Segoe UI", Tahoma, sans-serif;
          direction: rtl;
          display: flex;
          flex-direction: column-reverse;
          align-items: flex-start;
          gap: 6px;
          pointer-events: auto;
        }
        .barq-btn {
          display: flex;
          align-items: center;
          gap: 7px;
          background: rgba(15, 23, 36, 0.88);
          color: #f1f5f9;
          border: 1px solid rgba(103, 200, 249, 0.50);
          border-radius: 9px;
          padding: 6px 12px;
          font-size: 12.5px;
          font-weight: 600;
          cursor: pointer;
          box-shadow: 0 6px 20px rgba(0, 0, 0, 0.45);
          backdrop-filter: blur(10px);
          transition: background 0.14s ease, transform 0.12s ease;
          user-select: none;
        }
        .barq-btn:hover {
          background: rgba(24, 38, 58, 0.96);
          transform: translateY(-1px);
        }
        .barq-bolt {
          color: #67c8f9;
          font-size: 14px;
        }
        .barq-close {
          margin-right: 2px;
          opacity: 0.65;
          font-size: 12px;
          padding: 0 3px;
        }
        .barq-close:hover { opacity: 1; color: #f87171; }
        .barq-menu {
          display: none;
          flex-direction: column;
          gap: 3px;
          background: rgba(15, 23, 36, 0.96);
          border: 1px solid rgba(103, 200, 249, 0.40);
          border-radius: 10px;
          padding: 6px;
          min-width: 185px;
          box-shadow: 0 10px 28px rgba(0, 0, 0, 0.55);
        }
        .barq-menu.open { display: flex; }
        .barq-opt {
          background: transparent;
          border: none;
          color: #e2e8f0;
          text-align: right;
          padding: 7px 10px;
          border-radius: 7px;
          font-size: 12.5px;
          cursor: pointer;
          font-family: inherit;
        }
        .barq-opt:hover {
          background: rgba(103, 200, 249, 0.20);
          color: #67c8f9;
        }
      </style>
      <div class="barq-wrap" id="barqWrap">
        <div class="barq-btn" id="mainBtn">
          <span class="barq-bolt">⚡</span>
          <span id="btnText">تحميل الفيديو</span>
          <span class="barq-close" id="closeBtn" title="إخفاء">✕</span>
        </div>
        <div class="barq-menu" id="qMenu">
          <button class="barq-opt" data-q="best">🎬 أفضل جودة متاحة (MP4)</button>
          <button class="barq-opt" data-q="1080">📺 جودة عالية 1080p HD</button>
          <button class="barq-opt" data-q="720">📱 جودة متوسطة 720p</button>
          <button class="barq-opt" data-q="480">🎥 جودة 480p</button>
          <button class="barq-opt" data-q="audio">🎵 تحميل الصوت فقط (MP3)</button>
        </div>
      </div>
    `;

    wrapEl = shadow.getElementById("barqWrap");
    const mainBtn = shadow.getElementById("mainBtn");
    const closeBtn = shadow.getElementById("closeBtn");
    const menu = shadow.getElementById("qMenu");
    const btnText = shadow.getElementById("btnText");

    closeBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      dismissedForUrl = location.href;
      pillHost.remove();
      pillHost = null;
      wrapEl = null;
    });

    mainBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      menu.classList.toggle("open");
    });

    shadow.querySelectorAll(".barq-opt").forEach((opt) => {
      opt.addEventListener("click", async (e) => {
        e.stopPropagation();
        const quality = opt.getAttribute("data-q") || "best";
        menu.classList.remove("open");
        btnText.textContent = "جاري الإرسال...";
        const res = await chrome.runtime.sendMessage({
          type: "BARQ_DOWNLOAD",
          url: location.href,
          kind: "video",
          quality
        });
        btnText.textContent = res?.ok ? "✓ بدأ التحميل" : "⚠ شغّل Barq Files";
        setTimeout(() => {
          btnText.textContent = "تحميل الفيديو";
        }, 2500);
      });
    });

    document.documentElement.appendChild(pillHost);
  }

  function positionInsideVideo(video) {
    if (!wrapEl) return;
    const r = video.getBoundingClientRect();
    // Anchor INSIDE the video frame at the bottom-right corner, cleanly above the player control bar
    const rightGap = 14;
    const bottomOffset = 66;
    const rightPx = Math.max(8, window.innerWidth - r.right + rightGap);
    const bottomPx = Math.max(8, window.innerHeight - r.bottom + bottomOffset);
    wrapEl.style.right = `${Math.round(rightPx)}px`;
    wrapEl.style.bottom = `${Math.round(bottomPx)}px`;
    wrapEl.style.left = "auto";
    wrapEl.style.top = "auto";
  }

  let rafPending = false;
  function update() {
    rafPending = false;
    if (dismissedForUrl && dismissedForUrl !== location.href) {
      dismissedForUrl = null;
    }
    if (dismissedForUrl === location.href) return;

    const vid = findActiveVideo();
    if (vid) {
      createPill();
      positionInsideVideo(vid);
    } else if (pillHost) {
      pillHost.remove();
      pillHost = null;
      wrapEl = null;
    }
  }

  function scheduleUpdate() {
    if (!rafPending) {
      rafPending = true;
      requestAnimationFrame(update);
    }
  }

  update();
  window.addEventListener("scroll", scheduleUpdate, { passive: true });
  window.addEventListener("resize", scheduleUpdate, { passive: true });
  const observer = new MutationObserver(scheduleUpdate);
  observer.observe(document.documentElement, { childList: true, subtree: true });
})();
