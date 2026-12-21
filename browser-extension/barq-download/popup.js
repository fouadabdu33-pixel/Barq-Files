(async () => {
  const statusEl = document.getElementById("status");
  const autoCaptureEl = document.getElementById("autoCapture");
  const videoButtonEl = document.getElementById("videoButton");
  const qualityEl = document.getElementById("quality");
  const downloadBtn = document.getElementById("downloadPage");
  const msgEl = document.getElementById("msg");

  const settings = await chrome.runtime.sendMessage({ type: "BARQ_GET_SETTINGS" });
  autoCaptureEl.checked = !!settings?.autoCapture;
  videoButtonEl.checked = !!settings?.videoButton;
  qualityEl.value = settings?.defaultQuality || "best";

  const ping = await chrome.runtime.sendMessage({ type: "BARQ_PING" });
  if (ping?.ok) {
    statusEl.textContent = "● متصل بـ Barq Files";
    statusEl.className = "status on";
  } else {
    statusEl.textContent = "○ شغّل Barq Files";
    statusEl.className = "status off";
  }

  async function save() {
    await chrome.runtime.sendMessage({
      type: "BARQ_SET_SETTINGS",
      settings: {
        autoCapture: autoCaptureEl.checked,
        videoButton: videoButtonEl.checked,
        defaultQuality: qualityEl.value
      }
    });
  }

  autoCaptureEl.addEventListener("change", save);
  videoButtonEl.addEventListener("change", save);
  qualityEl.addEventListener("change", save);

  downloadBtn.addEventListener("click", async () => {
    const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
    if (!tab?.url || (!tab.url.startsWith("http://") && !tab.url.startsWith("https://"))) {
      msgEl.textContent = "هذه الصفحة لا تحتوي على رابط قابل للتحميل.";
      msgEl.style.color = "#f87171";
      return;
    }
    msgEl.textContent = "جاري الإرسال إلى برق داونلود...";
    msgEl.style.color = "#38bdf8";
    const res = await chrome.runtime.sendMessage({
      type: "BARQ_DOWNLOAD",
      url: tab.url,
      kind: "video",
      quality: qualityEl.value
    });
    if (res?.ok) {
      msgEl.textContent = "✓ تم بدء التحميل داخل Barq Files!";
      msgEl.style.color = "#34d399";
    } else {
      msgEl.textContent = "تعذر الاتصال — تأكد أن Barq Files يعمل.";
      msgEl.style.color = "#f87171";
    }
  });
})();
