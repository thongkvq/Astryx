/* =========================================================================
   Astryx v2.3.1 — Sovereign Liquid Glass Frontend Controller
   ========================================================================= */
(function () {
  "use strict";

  const SWATCHES = ["#FF0050", "#00A8FF", "#F5F8FF", "#D49B5E", "#1FD18B", "#9D4EDD", "#FF4DA6", "#FF6B00"];
  const MB_SOURCE_LABELS = [
    { val: "auto", label: "Tự động" },
    { val: "lhm", label: "Tích hợp" },
    { val: "hwinfo", label: "HWiNFO" },
    { val: "basic", label: "Cơ bản" },
  ];

  const FPS_KEY = "[Tổng hợp] FPS (game đang chạy)";
  const TEMP_MODE = "Theo nhiệt độ";
  const PRISM_MODE = "Lăng kính (Astral)";
  const LED_TEMP_SOURCES = [
    { key: "cpu", label: "CPU", ramLabel: "CPU" },
    { key: "gpu", label: "GPU", ramLabel: "GPU" },
    { key: "water", label: "Nước làm mát", ramLabel: "nước làm mát" },
    { key: "max", label: "Max CPU/GPU", ramLabel: "Max CPU/GPU" },
  ];
  const LED_PRESET_MATCH = {
    rog_strix: { mode: "Breathing", color: "#ff0a2b" },
    rog_strix_static: { mode: "Static", color: "#ff0a2b" },
    rog_glacial: { mode: "Static", color: "#cfefff" },
    rog_glacial_breath: { mode: "Breathing", color: "#3fb6e8" },
    rog_astral: { mode: PRISM_MODE },
    water_temp: { mode: TEMP_MODE, source: "water" },
  };
  const RAM_LED_NO_COLOR = new Set(["spectrum", "rainbow", "off"]);
  const RAM_LED_SPEED_LABELS = ["Rất nhanh", "Nhanh", "Trung bình", "Chậm", "Rất chậm"];
  const RAM_LED_EFFECTS_FALLBACK = [
    { key: "static", label: "Tĩnh" },
    { key: "breathing", label: "Thở" },
    { key: "flash", label: "Nhấp nháy" },
    { key: "spectrum", label: "Quang phổ" },
    { key: "rainbow", label: "Cầu vồng" },
    { key: "off", label: "Tắt" },
  ];

  // Ô chọn cảm biến cho 1 dòng LIVE FEED (withFps=false: bỏ FPS, dùng cho ô "ngoài game")
  function buildSensorSelect(current, withFps) {
    const sel = document.createElement("select");
    sel.className = "glass-select";
    const opts = new Map();
    opts.set("", "(Trống)");
    if (current) opts.set(current, current);
    opts.set("[Tổng hợp] CPU Package (Tctl/Tdie)", "CPU Package (nhiệt độ tổng)");
    opts.set("[Tổng hợp] RAM nóng nhất (SPD Hub)", "RAM nóng nhất");
    if (withFps) opts.set(FPS_KEY, "FPS (game đang chạy)");
    state.sensors.forEach((s) => {
      if (!withFps && s.key === FPS_KEY) return;
      opts.set(s.key, `${s.key} (${s.value})`);
    });
    opts.forEach((lbl, k) => {
      const o = document.createElement("option");
      o.value = k;
      o.textContent = lbl;
      if (k === current) o.selected = true;
      sel.appendChild(o);
    });
    return sel;
  }

  const state = {
    ready: false,
    hidden: false,
    view: "home",          // 'home' | 'mb' | 'gpu' | 'turzx' | 'aqua'
    mbSub: "lcd",          // 'lcd' | 'led' | 'fan' | 'ram' | 'ssd'
    gpuSub: "info",        // 'info' | 'led' | 'fan'
    cfg: null,
    meta: null,
    tel: null,
    sensors: [],           // cached scanned sensors list
    ramLedInfo: null,      // { loading, ok, sticks, error }
    ledPresets: null,      // null = chua tai / khong ho tro, array = danh sach preset ROG
    mbDraft: null,         // preview draft for Main 5" LCD
    mbDirty: false,
    pollTimer: null,
    previewTick: 0,
    lastMbLcdKey: "",
    activeDrag: false,
    update: null,          // UpdateState tu update_info()
    updateSupported: false,
    updateNotesOpen: false,
    gpuHist: { temp: [], usage: [], pwr: [], maxTemp: null, maxUsage: null, maxPwr: null },
  };

  const $ = (id) => document.getElementById(id);
  const api = () => window.pywebview && window.pywebview.api;

  // ---------------------------------------------------------------- Utils --
  function toast(msg, isErr = false) {
    const stack = $("toast-stack");
    if (!stack) return;
    const el = document.createElement("div");
    el.className = "toast" + (isErr ? " err" : "");
    el.innerHTML = `<span class="dot ${isErr ? "dot-garnet" : "dot-emerald"}"></span><span>${esc(msg)}</span>`;
    stack.appendChild(el);
    setTimeout(() => {
      el.style.opacity = "0";
      el.style.transform = "translateY(8px)";
      el.style.transition = "all 0.2s ease";
      setTimeout(() => el.remove(), 220);
    }, isErr ? 4000 : 2400);
  }

  let _confirmClose = null;
  function askConfirm(opts = {}) {
    if (_confirmClose) _confirmClose(false);
    const modal = $("confirm-modal");
    const okBtn = $("btn-confirm-ok");
    const cancelBtn = $("btn-confirm-cancel");
    if (!modal || !okBtn || !cancelBtn) {
      return Promise.resolve(false);
    }
    const eyebrow = $("confirm-eyebrow");
    const title = $("confirm-title");
    const msg = $("confirm-msg");
    if (eyebrow) eyebrow.textContent = opts.eyebrow || "XÁC NHẬN";
    if (title) title.textContent = opts.title || "Xác nhận";
    if (msg) msg.textContent = opts.message || "";
    okBtn.textContent = opts.okText || "Đồng ý";
    cancelBtn.textContent = opts.cancelText || "Huỷ";
    modal.classList.remove("hidden");

    return new Promise((resolve) => {
      const done = (val) => {
        if (_confirmClose !== done) return;
        _confirmClose = null;
        modal.classList.add("hidden");
        okBtn.removeEventListener("click", onOk);
        cancelBtn.removeEventListener("click", onCancel);
        modal.removeEventListener("click", onBackdrop);
        document.removeEventListener("keydown", onKey);
        resolve(!!val);
      };
      const onOk = () => done(true);
      const onCancel = () => done(false);
      const onBackdrop = (e) => { if (e.target === modal) done(false); };
      const onKey = (e) => { if (e.key === "Escape") { e.preventDefault(); done(false); } };
      _confirmClose = done;
      okBtn.addEventListener("click", onOk);
      cancelBtn.addEventListener("click", onCancel);
      modal.addEventListener("click", onBackdrop);
      document.addEventListener("keydown", onKey);
    });
  }

  function esc(s) {
    return String(s == null ? "" : s)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;");
  }

  function swapImg(imgEl, url) {
    if (!imgEl) return;
    const pre = new Image();
    pre.onload = () => {
      imgEl.src = url;
    };
    pre.src = url;
  }

  // v2.3.2: đổi ảnh có chuyển mờ (dùng cho hình card khi đổi vùng / góc nhìn)
  function swapImgFade(imgEl, url, ms = 380) {
    if (!imgEl) return;
    const pre = new Image();
    pre.onload = () => {
      const parent = imgEl.parentElement;
      if (!parent || !imgEl.offsetWidth) { imgEl.src = url; return; }
      if (getComputedStyle(parent).position === "static") parent.style.position = "relative";
      parent.querySelectorAll(".img-fade-ghost").forEach((g) => g.remove());
      const ghost = imgEl.cloneNode(false);
      ghost.removeAttribute("id");
      ghost.classList.add("img-fade-ghost");
      Object.assign(ghost.style, {
        position: "absolute", left: imgEl.offsetLeft + "px", top: imgEl.offsetTop + "px",
        width: imgEl.offsetWidth + "px", height: imgEl.offsetHeight + "px", margin: "0",
        pointerEvents: "none", transition: `opacity ${ms}ms cubic-bezier(0.4, 0, 0.2, 1)`, opacity: "1", zIndex: "2",
      });
      parent.appendChild(ghost);
      imgEl.src = url;
      requestAnimationFrame(() => requestAnimationFrame(() => { ghost.style.opacity = "0"; }));
      setTimeout(() => ghost.remove(), ms + 80);
    };
    pre.src = url;
  }

  function setSwitch(el, checked) {
    if (!el) return;
    el.setAttribute("aria-checked", checked ? "true" : "false");
  }

  function fmtDeg(v) {
    return v == null ? "--°" : `${Math.round(Number(v))}°`;
  }

  // ----------------------------------------------------------------- Skin --
  const VALID_SKINS = ["rog", "glacial", "astral", "classic"];
  let _skinSwitchTimer = null;
  function applySkin(skin) {
    const s = VALID_SKINS.includes(skin) ? skin : "rog";
    const root = document.documentElement;
    const prev = root.getAttribute("data-skin");
    if (prev && prev !== s) {
      root.classList.add("skin-switching");
      if (_skinSwitchTimer) clearTimeout(_skinSwitchTimer);
      _skinSwitchTimer = setTimeout(() => {
        root.classList.remove("skin-switching");
        _skinSwitchTimer = null;
      }, 240);
    }
    root.setAttribute("data-skin", s);
    document.querySelectorAll("#skin-grid button").forEach((btn) => {
      const active = btn.dataset.skinVal === s;
      btn.classList.toggle("active", active);
      btn.setAttribute("aria-checked", active ? "true" : "false");
    });
  }

  // ---------------------------------------------------------------- Theme --
  function applyTheme(mode, sysTheme) {
    const eff = mode === "system" ? (sysTheme || "dark") : mode;
    const effTheme = eff === "light" ? "light" : "dark";
    document.documentElement.setAttribute("data-theme", effTheme);
    if (state.lastIconTheme !== effTheme) {   // icon taskbar/khay đổi theo theme
      state.lastIconTheme = effTheme;
      try { if (api() && api().notify_theme) api().notify_theme(effTheme); } catch (_) {}
    }
    document.querySelectorAll("#skin-grid button").forEach((btn) => {
      btn.addEventListener("click", async () => {
        const skin = btn.dataset.skinVal;
        if (!VALID_SKINS.includes(skin)) return;
        if (state.cfg) state.cfg.ui_skin = skin;
        applySkin(skin);
        try {
          if (api() && typeof api().set_ui_skin === "function") {
            await api().set_ui_skin(skin);
          }
        } catch (_) {}
      });
    });

    document.querySelectorAll("#theme-seg button").forEach((btn) => {
      btn.classList.toggle("active", btn.dataset.themeVal === mode);
    });
  }

  // -------------------------------------------------------------- UI scale --
  function applyUiScale(pct) {
    const v = [100, 125, 150].includes(Number(pct)) ? Number(pct) : 100;
    // Ban Rust phong goc bang zoom cua WebView2 (script khoi tao dat co):
    // khong phong CSS chong len, chi doi nut dang chon.
    if (window.__astryxNativeZoom) {
      if (document.documentElement.style.zoom) document.documentElement.style.zoom = "";
    } else {
      document.documentElement.style.zoom = v === 100 ? "" : String(v / 100);
    }
    document.querySelectorAll("#scale-seg button").forEach((btn) => {
      btn.classList.toggle("active", Number(btn.dataset.scaleVal) === v);
    });
  }

  // ------------------------------------------------------------ Navigation --
  function navigate(view, sub) {
    state.view = view;
    if (view === "mb" && sub) state.mbSub = sub;
    if (view === "gpu") {
      if (sub === "info" || sub === "led" || sub === "fan") state.gpuSub = sub;
      else if (!["info", "led", "fan"].includes(state.gpuSub)) state.gpuSub = "info";
    }

    if (view !== "turzx") turzxLeave();
    if (!(view === "mb" && state.mbSub === "fan")) waterLeave();
    ssdWatch(view === "mb" && state.mbSub === "ssd");
    try { api().ui_state(view, view === "mb" ? state.mbSub : view === "gpu" ? state.gpuSub : ""); } catch (_) {}
    $("view-home").classList.toggle("hidden", view !== "home");
    $("view-mb").classList.toggle("hidden", view !== "mb");
    $("view-gpu").classList.toggle("hidden", view !== "gpu");
    if ($("view-turzx")) $("view-turzx").classList.toggle("hidden", view !== "turzx");
    if ($("view-aqua")) $("view-aqua").classList.toggle("hidden", view !== "aqua");

    // Morph Top Command Dock (stays pure status + device breadcrumb only)
    const isHome = view === "home";
    $("dock-brand").classList.toggle("hidden", !isHome);
    $("dock-crumb").classList.toggle("hidden", isHome);
    $("btn-quick-swap").classList.toggle("hidden", isHome);

    if (view === "mb") {
      $("crumb-dot").className = "dot dot-garnet";
      $("crumb-title").textContent = "X870E Glacial";
      $("swap-dot").className = "dot dot-champagne";
      $("swap-label").textContent = "RTX 5080";
      renderSubnav("mb-subnav", [
        { id: "lcd", label: "LCD", dot: "dot-garnet" },
        { id: "led", label: "LED", dot: "dot-garnet" },
        { id: "fan", label: "FAN", dot: "dot-garnet" },
        { id: "ram", label: "RAM", dot: "dot-garnet" },
        { id: "ssd", label: "SSD", dot: "dot-garnet" },
      ], state.mbSub, (id) => navigate("mb", id));

      $("mb-sub-lcd").classList.toggle("hidden", state.mbSub !== "lcd");
      $("mb-sub-led").classList.toggle("hidden", state.mbSub !== "led");
      $("mb-sub-fan").classList.toggle("hidden", state.mbSub !== "fan");
      $("mb-sub-ssd").classList.toggle("hidden", state.mbSub !== "ssd");
      $("mb-sub-ram").classList.toggle("hidden", state.mbSub !== "ram");

      renderMbWorkspace();
      if (state.mbSub === "led") {
        loadRamLedInfo();
        loadLedPresets();
      }
      if (state.mbSub === "fan") waterEnter();
      renderBoardPins();
      refreshMbLcdPreview(true);
    } else if (view === "gpu") {
      $("crumb-dot").className = "dot dot-champagne";
      $("crumb-title").textContent = "ROG Astral RTX 5080";
      $("swap-dot").className = "dot dot-ice";
      $("swap-label").textContent = 'Màn 5.2" TURZX';
      renderSubnav("gpu-subnav", [
        { id: "info", label: "Thông số", dot: "dot-champagne" },
        { id: "led", label: "LED", dot: "dot-champagne" },
        { id: "fan", label: "Fan", dot: "dot-champagne" },
      ], state.gpuSub, (id) => navigate("gpu", id));

      $("gpu-sub-info").classList.toggle("hidden", state.gpuSub !== "info");
      $("gpu-sub-led").classList.toggle("hidden", state.gpuSub !== "led");
      $("gpu-sub-fan").classList.toggle("hidden", state.gpuSub !== "fan");
      refreshGpuHero(true);
      vgaEnter();
    } else if (view === "turzx") {
      $("crumb-dot").className = "dot dot-ice";
      $("crumb-title").textContent = 'Màn 5.2" TURZX';
      $("swap-dot").className = "dot dot-ice";
      $("swap-label").textContent = "Aqua Computer";
      renderSubnav("turzx-subnav", [
        { id: "main", label: 'Màn 5.2" TURZX', dot: "dot-ice" },
      ], "main", () => {});
      turzxEnter();
    } else if (view === "aqua") {
      $("crumb-dot").className = "dot dot-ice";
      $("crumb-title").textContent = "AQUA COMPUTER";
      $("swap-dot").className = "dot dot-garnet";
      $("swap-label").textContent = "X870E Glacial";
      aquaEnter();
    } else {
      refreshMbLcdPreview(true);
      refreshGpuHero(true);
      turzxSyncHomeStatus(state.tel && state.tel.status && state.tel.status.turzx);
      vgaSyncHomeStatus();
    }
  }

  function renderSubnav(containerId, items, activeId, onPick) {
    const nav = $(containerId);
    if (!nav) return;
    nav.innerHTML = "";
    items.forEach((it) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "editorial-tab" + (it.id === activeId ? " active" : "");
      btn.innerHTML = (it.id === activeId ? `<span class="dot ${it.dot}"></span>` : "") + `<span>${esc(it.label)}</span>`;
      btn.addEventListener("click", () => onPick(it.id));
      nav.appendChild(btn);
    });
  }

  // ------------------------------------------------------------ Telemetry --
  function applyTelemetry(tel) {
    if (!tel) return;
    state.tel = tel;
    if (tel.ssd && state.view === "mb" && state.mbSub === "ssd") renderSsdData(tel.ssd);
    if (tel.ram && state.view === "mb" && state.mbSub === "ram") renderRamData(tel.ram);
    const st = tel.status || {};

    // Online dot
    $("online-dot").className = "dot " + (st.online ? "dot-emerald" : "dot-muted");
    $("online-label").textContent = st.online ? "Trực tuyến" : "Chờ thiết bị";

    // Auto-follow Windows theme if set to 'system'
    if (state.cfg && state.cfg.ui_theme === "system" && tel.sys_theme) {
      applyTheme("system", tel.sys_theme);
    }

    // Home editorial numbers
    $("h-cpu").textContent = fmtDeg(tel.cpu_temp);
    $("h-ram").textContent = fmtDeg(tel.ram_temp);
    $("h-gpu").textContent = fmtDeg(tel.gpu_temp);
    $("h-pwr").textContent = tel.gpu_power != null ? `${tel.gpu_power} W` : "-- W";
    $("h-cpu-pwr").textContent = tel.cpu_power != null ? `${tel.cpu_power} W` : "-- W";
    const wt = tel.water || {};
    const wv = wt.temp != null ? Number(wt.temp) : null;
    $("h-water").textContent = wv != null && isFinite(wv) ? `${wv.toFixed(1)}°` : "--°";
    $("h-water-stat").classList.toggle("ed-alarm", wt.alarm === "temp");
    const haPress = $("ha-press");
    if (haPress) haPress.classList.toggle("ha-alarm", wt.alarm === "pressure");

    // Home console rows
    const mapRow = (key, dotId, subId, txtId, okWord = "Hoạt động") => {
      const dotEl = $(dotId), subEl = $(subId), tEl = $(txtId);
      if (!dotEl || !subEl || !tEl) return;
      const info = st[key] || { ok: false, sub: "--" };
      dotEl.className = "dot " + (info.ok ? "dot-emerald" : "dot-muted");
      subEl.textContent = info.sub || "--";
      tEl.textContent = info.ok ? okWord : "Chưa kết nối";
      tEl.classList.toggle("offline", !info.ok);
    };
    mapRow("mb_lcd", "st-dot-mb-lcd", "st-sub-mb-lcd", "st-txt-mb-lcd");
    mapRow("mb_led", "st-dot-mb-led", "st-sub-mb-led", "st-txt-mb-led");
    mapRow("mb_fan", "st-dot-mb-fan", "st-sub-mb-fan", "st-txt-mb-fan");
    mapRow("vga_sensor", "st-dot-vga-sensor", "st-sub-vga-sensor", "st-txt-vga-sensor", "Trực tiếp");
    turzxSyncHomeStatus(st.turzx);
    vgaSyncHomeStatus();

    // Main Vitrine Telemetry
    $("mb-t-cpu").textContent = fmtDeg(tel.cpu_temp);
    $("mb-t-ram").textContent = fmtDeg(tel.ram_temp);
    $("mb-t-clk").textContent = tel.cpu_clock != null ? String(tel.cpu_clock) : "--";

    const mbOk = st.mb_lcd && st.mb_lcd.ok;
    $("mb-vf-dot").className = "dot " + (mbOk ? "dot-emerald" : "dot-muted");
    $("mb-vf-title").textContent = tel.mb_live_running
      ? "Đang đẩy thông số trực tiếp"
      : (mbOk ? "Màn hình 5\" đã kết nối" : "Đang xem trước trực tiếp");
    $("mb-vf-sub").textContent = `Độ sáng ${state.cfg.brightness}% · ` +
      (state.cfg.standby_wallpaper ? "Giữ hình nền standby" : "Tắt khi standby");

    // Live sensor values inside Main LCD sensor table (without clobbering focused inputs!)
    if (state.view === "mb" && state.mbSub === "lcd" && tel.mb_rows && tel.mb_rows.length) {
      tel.mb_rows.forEach((pair, idx) => {
        const el = document.getElementById(`mb-live-val-${idx}`);
        if (el) el.textContent = pair[1] || "--";
      });
    }

    // Update Main Fan / LED live numbers (if not actively dragging a curve node)
    if (state.view === "mb" && !state.activeDrag) {
      if (state.mbSub === "fan") {
        updateFanLiveNumbers();
        renderBoardPins();
      } else if (state.mbSub === "led") {
        updateMbLedLiveTemp();
      }
    }

    // GPU Vitrine Telemetry (ROG Astral RTX 5080)
    const setTxt = (id, v) => { const el = $(id); if (el) el.textContent = v; };
    setTxt("gpu-t-temp", fmtDeg(tel.gpu_temp));
    setTxt("gpu-t-usage", tel.gpu_usage != null ? `${tel.gpu_usage}%` : "--%");
    setTxt("gpu-t-clk", tel.gpu_clock != null ? `${tel.gpu_clock}` : "--");
    setTxt("gpu-t-vram", tel.gpu_vram != null ? `${tel.gpu_vram}%` : "--%");
    setTxt("gpu-t-pwr", tel.gpu_power != null ? `${tel.gpu_power} W` : "-- W");
    setTxt("gpu-t-fan", tel.gpu_fan != null ? `${tel.gpu_fan}` : "--");
    vgaRecordTelemetry(tel);
    if (state.view === "gpu") {
      if (state.gpuSub === "info") renderGpuInfoCharts();
      else if (state.gpuSub === "fan" && !state.activeDrag) vgaUpdateFanLive();
    }

    // Upload progress bar (Main 5" LCD)
    const up = tel.upload || {};
    const mbUpWrap = document.getElementById("mb-upload-wrap");
    if (mbUpWrap) {
      if (up.target === "mb" && (up.active || up.pct > 0)) {
        mbUpWrap.classList.remove("hidden");
        const mMsg = document.getElementById("mb-upload-msg");
        const mPct = document.getElementById("mb-upload-pct");
        const mFill = document.getElementById("mb-upload-fill");
        const pct = Math.round((up.pct || 0) * 100);
        if (mMsg) mMsg.textContent = up.msg || "Đang nạp...";
        if (mPct) mPct.textContent = `${pct}%`;
        if (mFill) mFill.style.width = `${pct}%`;
      } else {
        mbUpWrap.classList.add("hidden");
      }
    }

    // Periodic live preview image refresh
    state.previewTick++;
    if (state.view === "home") {
      if (state.previewTick % 2 === 0) {
        refreshMbLcdPreview(false);
      }
    } else if (state.view === "mb") {
      const dm = state.mbDraft ? state.mbDraft.mode : 4;
      if (dm === 4 || dm === 3) {
        refreshMbLcdPreview(false);
      }
    }

    // OTA update status from telemetry (cap nhat thanh tien do khong goi them API moi giay)
    if (tel.update && typeof tel.update === "object") {
      otaHandleTelemetry(tel.update);
    }

    // Aqua Computer live telemetry (cap nhat so lieu, khong de ban nhap)
    aquaApplyTelemetry(tel);
  }

  function refreshMbLcdPreview(force) {
    const d = state.mbDraft || { mode: state.cfg.mode, mode_index: state.cfg.mode_index, theme: state.cfg.live.theme };
    const ts = Date.now();
    const url = `/api/preview/mb_lcd?mode=${d.mode}&idx=${d.mode_index}&theme=${d.theme}&t=${ts}`;
    if (state.view === "home") {
      swapImg($("home-mb-lcd"), url);
    } else if (state.view === "mb") {
      swapImg($("mb-vitrine-lcd"), url);
    }
  }

  function refreshGpuHero(force) {
    if (!force && state.gpuHeroLoaded) return;
    state.gpuHeroLoaded = true;
    const dpr = window.devicePixelRatio || 1;
    const ts = Date.now();
    if (state.view === "home") {
      swapImg($("home-gpu-img"), `/api/preview/vga_hero?view=side&sel=none&w=${Math.min(1400, Math.round(820 * dpr))}&t=${ts}`);
    } else if (state.view === "gpu") {
      swapImg($("gpu-hero-img"), `/api/preview/vga_hero?view=side&sel=none&w=${Math.min(1200, Math.round(640 * dpr))}&t=${ts}`);
    }
  }

  // =========================================================================
  //  MAINBOARD WORKSPACE: LCD / LED / FAN
  // =========================================================================
  function renderMbWorkspace() {
    if (state.mbSub === "lcd") renderMbLcdPanel();
    else if (state.mbSub === "led") renderMbLedPanel();
    else if (state.mbSub === "fan") renderMbFanPanel();
    else if (state.mbSub === "ssd") renderSsdPanel();
    else if (state.mbSub === "ram") renderRamData((state.tel && state.tel.ram) || null);
  }

  // ------------------------- MB RAM (chỉ xem) -------------------------
  const RAM_COLORS = ["var(--accent-hi)", "var(--ice)", "var(--accent-2)", "var(--emerald)"];
  const SMB_NAMES = { lcd: 'Màn 5" · chế độ Thông số', live: "Live Telemetry", tab: "Tab RAM", fan: "Quạt theo nhiệt RAM" };
  const SMB_GOTO = { lcd: "mb:lcd", fan: "mb:fan" };
  const fmtBytes = (b) => (b == null ? "--" : b >= 1073741824 ? (b / 1073741824).toFixed(1) + " GB" : Math.round(b / 1048576) + " MB");
  const stickLabel = (n) => String(n || "").replace(/\s*\(#\d+\)\s*$/, "").replace(/\s+-\s+/, " ");

  function ramChart(sticks) {
    const box = $("ram-chart-box");
    if (!box) return;
    const W = Math.max(240, Math.round(box.clientWidth || 480)), H = 120;
    const all = sticks.flatMap((s) => s.hist || []);
    if (all.length < 2) { box.innerHTML = `<div class="ram-wait">Đang gom dữ liệu nhiệt độ...</div>`; return; }
    const lo = Math.min(30, ...all) - 2, hi = Math.max(60, ...all) + 2, n = 60;
    const y = (t) => H - ((t - lo) / (hi - lo)) * H;
    const lines = sticks.map((s, si) => {
      const h = s.hist || [];
      if (h.length < 2) return "";
      const x = (i) => W - (h.length - 1 - i) * (W / (n - 1));
      const d = h.map((t, i) => (i ? "L" : "M") + x(i).toFixed(1) + " " + y(t).toFixed(1)).join(" ");
      return `<path d="${d}" fill="none" stroke="${RAM_COLORS[si % 4]}" stroke-width="1.8" stroke-linejoin="round"/>`;
    }).join("");
    box.innerHTML = `<svg width="${W}" height="${H + 18}" viewBox="0 0 ${W} ${H + 18}" style="display:block">${lines}
      <text x="0" y="${H + 14}" font-size="10" fill="currentColor" opacity=".5">10 phút trước</text>
      <text x="${W}" y="${H + 14}" font-size="10" text-anchor="end" fill="currentColor" opacity=".5">bây giờ · 10 giây/điểm</text></svg>`;
  }

  function renderRamData(ram) {
    const top = $("ram-top");
    if (!top) return;
    if (!ram) { top.innerHTML = `<div class="ram-empty">Đang đọc RAM...</div>`; return; }
    const sticks = ram.sticks || [];
    const mem = ram.mem;
    $("ram-hint").textContent = `${sticks.length ? sticks.length + " thanh · " : ""}${mem ? (mem.total / 1073741824).toFixed(0) + " GB · " : ""}nhiệt đọc ${ram.interval || 10} giây/lần, chỉ xem`;
    const stickCards = sticks.map((s, i) => `
      <div class="ram-card">
        <div class="ram-head"><span class="ram-slot"><span class="ram-dot" style="background:${RAM_COLORS[i % 4]}"></span>THANH ${i + 1}</span><span class="ram-tag">DDR5</span></div>
        <div class="ram-name" title="${esc(s.name)}">${esc(stickLabel(s.name))}</div>
        <div class="ram-row"><span class="ram-temp">${fmtNum(s.temp)}<small>°C</small></span><span class="ram-sub">Cao nhất phiên <b>${fmtNum(s.max)}°</b></span></div>
      </div>`).join("");
    const noStick = sticks.length ? "" : `<div class="ram-card ram-card-empty"><div class="ram-head"><span class="ram-slot">NHIỆT THANH RAM</span></div>
        <div class="ram-name">${esc(ram.error || (ram.active ? "Đang đọc lần đầu..." : "Chưa đọc được nhiệt RAM"))}</div></div>`;
    const usedPct = mem ? (mem.used / mem.total) * 100 : 0;
    const memCard = mem ? `
      <div class="ram-card ram-use">
        <div class="ram-head"><span class="ram-slot">DUNG LƯỢNG</span><span class="ram-tag">Windows</span></div>
        <div class="big">${(mem.used / 1073741824).toFixed(1)}<small>/ ${(mem.total / 1073741824).toFixed(1)} GB đang dùng</small></div>
        <div class="ram-bar"><i style="width:${usedPct.toFixed(1)}%"></i></div>
        <div class="ram-legend"><span>Đang dùng ${usedPct.toFixed(0)}%</span><span>Trống ${(100 - usedPct).toFixed(0)}%</span></div>
      </div>` : "";
    top.innerHTML = stickCards + noStick + memCard;
    top.style.gridTemplateColumns = `repeat(${Math.max(1, sticks.length || 1)}, minmax(0, 1fr)) minmax(0, 1.25fr)`;

    const mx = sticks.reduce((m, s) => (s.max != null && (m == null || s.max > m) ? s.max : m), null);
    $("ram-kpis").innerHTML = sticks.map((s, i) => `<div><div class="v">${fmtNum(s.temp)}°</div><div class="l"><span class="ram-dot" style="background:${RAM_COLORS[i % 4]}"></span>THANH ${i + 1}</div></div>`).join("")
      + `<div><div class="v">${fmtNum(mx)}°</div><div class="l">CAO NHẤT PHIÊN</div></div>`;
    ramChart(sticks);

    const procs = ram.procs || [];
    const pmax = procs.length ? procs[0].bytes : 1;
    $("ram-procs").innerHTML = procs.length ? procs.map((p) => `
      <div class="ram-p"><span class="n" title="${esc(p.name)}">${esc(p.name)}</span><span class="g">${fmtBytes(p.bytes)}</span><span class="b"><i style="width:${Math.round((p.bytes / pmax) * 100)}%"></i></span></div>`).join("")
      : `<div class="ram-wait">Đang lấy danh sách...</div>`;

    const rs = ram.reasons || [];
    const on = rs.some((r) => r.on);
    const st = $("smb-st");
    st.classList.toggle("on", on);
    st.classList.toggle("on", on && !ram.error);
    st.querySelector("span").textContent = ram.error ? "Chưa có bộ đọc cảm biến" : on ? `Đang đọc · ${ram.interval || 10} giây/lần · 1 lần đọc dùng chung` : "SMBus nghỉ";
    $("smb-rows").innerHTML = rs.map((r) => `
      <div class="smb-row${r.on ? " on" : ""}"><span class="d"></span>
        <div class="t"><b>${esc(SMB_NAMES[r.key] || r.key)}</b><span>${esc(r.why || "")}</span></div>
        <span class="s">${r.on ? (ram.error ? "Cần đọc" : "Đang đọc") : "Không cần"}</span>
        ${SMB_GOTO[r.key] ? `<button class="glass-pill pill-sm" type="button" data-goto="${SMB_GOTO[r.key]}">Tới ${r.key === "lcd" ? "LCD" : "FAN"}</button>` : `<span></span>`}
      </div>`).join("");
    $("smb-rows").querySelectorAll("[data-goto]").forEach((b) => b.addEventListener("click", () => {
      const [v, sub] = b.dataset.goto.split(":");
      navigate(v, sub);
    }));
    $("smb-ago").textContent = ram.ago == null ? "—" : ram.ago < 2 ? "vừa xong" : `${Math.round(ram.ago)} giây trước`;
    $("smb-ms").textContent = ram.ms ? `${ram.ms} ms` : "—";
  }

  // ------------------------- MB SSD (chỉ đọc) -------------------------
  function ssdWatch(on) {
    on = !!on;
    if (state.ssdWatching === on) return;
    state.ssdWatching = on;
    try { api().ssd_watch(on); } catch (_) {}
  }
  const fmtRate = (bps) => {
    if (bps == null) return ["--", ""];
    if (bps >= 1e9) return [(bps / 1e9).toFixed(2), "GB/s"];
    if (bps >= 1e6) return [(bps / 1e6).toFixed(0), "MB/s"];
    return [(bps / 1e3).toFixed(0), "KB/s"];
  };
  const fmtGB = (gb) => {
    if (gb == null) return ["--", ""];
    return gb >= 1000 ? [(gb / 1000).toFixed(1), "TB"] : [gb.toFixed(0), "GB"];
  };
  const fmtNum = (v, d = 0) => (v == null ? "--" : Number(v).toFixed(d));

  function renderSsdPanel() {
    const sc = state.cfg.ssd || (state.cfg.ssd = { alert_on: false, alert_c: 70, sel: "" });
    setSwitch($("ssd-alert-sw"), !!sc.alert_on);
    if (document.activeElement !== $("ssd-alert-c")) $("ssd-alert-c").value = sc.alert_c;
    renderSsdData((state.tel && state.tel.ssd) || null);
  }

  function ssdChart(hist, thr) {
    const box = $("ssd-chart-box");
    if (!box) return;
    const W = Math.max(240, Math.round(box.clientWidth || 480)), H = 110;
    const pts = hist || [];
    if (pts.length < 2) { box.innerHTML = `<div class="ssd-wait">Đang gom dữ liệu nhiệt độ...</div>`; return; }
    const lo = Math.min(35, ...pts) - 2, hi = Math.max(thr + 5, ...pts) + 2;
    const n = 150;                                  // 150 mẫu x 4s = 10 phút
    const x = (i) => W - (pts.length - 1 - i) * (W / (n - 1));
    const y = (t) => H - ((t - lo) / (hi - lo)) * H;
    const d = pts.map((t, i) => (i ? "L" : "M") + x(i).toFixed(1) + " " + y(t).toFixed(1)).join(" ");
    const x0 = x(0).toFixed(1), last = pts[pts.length - 1];
    box.innerHTML = `<svg width="${W}" height="${H + 18}" viewBox="0 0 ${W} ${H + 18}" style="display:block">
      <defs><linearGradient id="ssdg" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="var(--curve-stroke)" stop-opacity=".28"/><stop offset="1" stop-color="var(--curve-stroke)" stop-opacity="0"/></linearGradient></defs>
      <line x1="0" x2="${W}" y1="${y(thr).toFixed(1)}" y2="${y(thr).toFixed(1)}" stroke="var(--accent-2)" stroke-dasharray="4 4" opacity=".85"/>
      <text x="${W - 4}" y="${(y(thr) - 5).toFixed(1)}" text-anchor="end" font-size="10" fill="var(--accent-2)">Cảnh báo ${thr}°C</text>
      <path d="${d} L ${W} ${H} L ${x0} ${H} Z" fill="url(#ssdg)"/>
      <path d="${d}" fill="none" stroke="var(--curve-stroke)" stroke-width="1.8" stroke-linejoin="round"/>
      <circle cx="${W}" cy="${y(last).toFixed(1)}" r="3.5" fill="var(--curve-stroke)"/>
      <text x="0" y="${H + 14}" font-size="10" fill="currentColor" opacity=".5">10 phút trước</text>
      <text x="${W}" y="${H + 14}" font-size="10" text-anchor="end" fill="currentColor" opacity=".5">bây giờ</text></svg>`;
  }

  function renderSsdData(ssd) {
    const wrap = $("ssd-drives"), det = $("ssd-detail");
    if (!wrap) return;
    const sc = state.cfg.ssd || {};
    const drives = (ssd && ssd.drives) || [];
    if (!drives.length) {
      wrap.innerHTML = `<div class="ssd-empty">${esc((ssd && ssd.error) || "Đang đọc ổ cứng...")}</div>`;
      det.innerHTML = "";
      $("ssd-hint").textContent = "đọc nhiệt độ & SMART, không ghi gì xuống ổ";
      return;
    }
    $("ssd-hint").textContent = `${drives.length} ổ · đọc nhiệt độ & SMART, không ghi gì xuống ổ`;
    let sel = drives.find((d) => d.id === sc.sel) || drives[0];
    const sig = drives.map((d) => d.id).join("|");
    if (wrap.dataset.sig !== sig) {
      wrap.dataset.sig = sig;
      wrap.innerHTML = drives.map((d, i) => `
        <button class="ssd-card" type="button" data-id="${esc(d.id)}">
          <div class="ssd-top"><span class="ssd-slot">Ổ ${i + 1}</span><span class="ssd-tag">${esc(d.kind)}</span></div>
          <div class="ssd-name" title="${esc(d.name)}">${esc(d.name)}</div>
          <div class="ssd-row"><span class="ssd-temp"></span><span class="ssd-health"></span></div>
          <div class="ssd-bar"><i></i></div>
          <div class="ssd-cap"></div>
        </button>`).join("");
      wrap.querySelectorAll(".ssd-card").forEach((b) => b.addEventListener("click", () => {
        sc.sel = b.dataset.id;
        api().ssd_save({ sel: sc.sel });
        renderSsdData(state.tel && state.tel.ssd);
      }));
    }
    drives.forEach((d) => {
      const b = wrap.querySelector(`.ssd-card[data-id="${CSS.escape(d.id)}"]`);
      if (!b) return;
      b.classList.toggle("selected", d.id === sel.id);
      b.querySelector(".ssd-temp").innerHTML = `${fmtNum(d.temp)}<small>°C</small>`;
      b.querySelector(".ssd-health").innerHTML = d.health == null ? "" : `Sức khoẻ <b>${fmtNum(d.health)}%</b>`;
      b.querySelector(".ssd-bar i").style.width = `${Math.max(0, Math.min(100, d.used_pct || 0))}%`;
      b.querySelector(".ssd-cap").textContent = d.used_pct == null ? "Không rõ dung lượng" : `Đã dùng ${fmtNum(d.used_pct)}%`;
    });
    const thr = Number(sc.alert_c || 70);
    const w = fmtGB(sel.written_gb), rd = fmtGB(sel.read_gb), rr = fmtRate(sel.r_bps), wr = fmtRate(sel.w_bps);
    const cell = (l, v, u, ok) => `<div class="ssd-cell"><div class="l">${l}</div><div class="v${ok ? " ok" : ""}">${v}${u ? `<small>${u}</small>` : ""}</div></div>`;
    det.innerHTML = `
      <div class="ssd-chart">
        <div class="micro-label">NHIỆT ĐỘ · ${esc(sel.name)}</div>
        <div class="ssd-kpis">
          <div class="ssd-kpi"><div class="v">${fmtNum(sel.temp)}°</div><div class="l">HIỆN TẠI</div></div>
          <div class="ssd-kpi"><div class="v">${fmtNum(sel.max)}°</div><div class="l">CAO NHẤT PHIÊN</div></div>
          <div class="ssd-kpi"><div class="v">${thr}°</div><div class="l">NGƯỠNG CẢNH BÁO</div></div>
        </div>
        <div id="ssd-chart-box"></div>
      </div>
      <div>
        <div class="micro-label" style="margin-bottom:8px">SMART</div>
        <div class="ssd-smart">
          ${cell("SỨC KHOẺ", sel.health == null ? "--" : fmtNum(sel.health) + "%", "", sel.health != null && sel.health >= 90)}
          ${cell("DỰ PHÒNG CÒN", sel.spare == null ? "--" : fmtNum(sel.spare) + "%", "", sel.spare != null && sel.spare >= 50)}
          ${cell("ĐÃ GHI", w[0], w[1])}
          ${cell("ĐÃ ĐỌC", rd[0], rd[1])}
          ${cell("ĐỌC LÚC NÀY", rr[0], rr[1])}
          ${cell("GHI LÚC NÀY", wr[0], wr[1])}
        </div>
      </div>`;
    ssdChart(sel.hist, thr);
  }


  // ------------------------- MB LCD -------------------------
  function markMbDraftDirty(dirty) {
    state.mbDirty = !!dirty;
    $("mb-lcd-dirty-badge").classList.toggle("hidden", !state.mbDirty);
    dockSetDirty("mb-sub-lcd", state.mbDirty);
  }

  // ---------------- Thanh Áp dụng cố định (đáy phải mỗi workspace) ----------------
  const DOCK_APPLY = {
    "mb-sub-lcd": "btn-mb-lcd-apply",
    "mb-sub-led": "btn-mb-led-apply",
    "mb-sub-fan": "btn-fan-apply",
    "mb-sub-ssd": "btn-ssd-apply",
    "turzx-sub-main": "btn-turzx-apply",
  };
  const dockDirty = {};
  function dockSetDirty(subId, dirty) {
    dockDirty[subId] = !!dirty;
    refreshDocks();
  }
  function refreshDocks() {
    document.querySelectorAll(".apply-dock").forEach((dock) => {
      const ws = dock.parentElement;
      const sub = [...ws.querySelectorAll(".subpanel")].find((p) => !p.classList.contains("hidden"));
      const sid = sub ? sub.id : "";
      const turzxUnsupported = sid === "turzx-sub-main" && !(state.cfg && state.cfg.turzx);
      Object.entries(DOCK_APPLY).forEach(([k, bid]) => {
        const b = $(bid);
        if (b && b.parentElement === dock.querySelector(".ad-btns")) {
          b.classList.toggle("hidden", k !== sid || turzxUnsupported);
        }
      });
      const h2 = sub && sub.querySelector("h2");
      dock.querySelector(".ad-title").textContent = h2 ? h2.textContent.trim() : "";
      const dirty = !!dockDirty[sid];
      const readOnly = (sid && !DOCK_APPLY[sid]) || turzxUnsupported;
      dock.classList.toggle("is-dirty", dirty && !readOnly);
      dock.classList.toggle("is-readonly", !!readOnly);
      dock.querySelector(".ad-state").textContent = turzxUnsupported
        ? "Chưa hỗ trợ"
        : readOnly
          ? "Tab chỉ xem, không có gì cần áp dụng"
          : dirty
            ? "Có thay đổi chưa áp dụng"
            : "Chưa có thay đổi";
    });
  }
  function setupApplyDocks() {
    ["mb-workspace", "turzx-workspace"].forEach((wsId) => {
      const ws = $(wsId);
      if (!ws || ws.querySelector(".apply-dock")) return;
      const dock = document.createElement("div");
      dock.className = "apply-dock";
      dock.innerHTML = `<span class="ad-msg"><i></i><span class="ad-state"></span><span class="ad-sep">·</span><b class="ad-title"></b></span><div class="ad-btns"></div>`;
      ws.appendChild(dock);
      ws.querySelectorAll(".subpanel").forEach((sub) => {
        const b = $(DOCK_APPLY[sub.id]);
        if (!b) return;
        dock.querySelector(".ad-btns").appendChild(b);
        new MutationObserver(refreshDocks).observe(sub, { attributes: true, attributeFilter: ["class"] });
        b.addEventListener("click", () => { if (sub.id !== "mb-sub-lcd" && sub.id !== "turzx-sub-main") dockSetDirty(sub.id, false); });
        if (sub.id === "mb-sub-lcd" || sub.id === "turzx-sub-main") return; // LCD main và TURZX tự quản lý trạng thái nháp
        const mark = (e) => { if (!(e && e.target && e.target.closest && e.target.closest("[data-nodirty]"))) dockSetDirty(sub.id, true); };
        sub.addEventListener("input", mark);
        sub.addEventListener("change", mark);
        sub.addEventListener("click", (e) => {
          if (e.target.closest(".swatch-btn, .color-bead, .watch-switch, .seg-trough button, .thumb-item")) mark(e);
        });
        sub.addEventListener("pointerup", (e) => { if (e.target.closest("svg")) mark(e); });
      });
    });
    refreshDocks();
  }

  function renderMbLcdPanel() {
    const d0 = state.mbDraft;
    const lcdOff = Number(d0.mode) === 0;
    if (!lcdOff) state.mbLastMode = Number(d0.mode);
    // Khi tắt màn: vẫn hiện chế độ trước đó (mờ) để bật lại là về đúng chỗ cũ
    const d = lcdOff ? Object.assign({}, d0, { mode: Number(state.mbLastMode || 4) }) : d0;
    setSwitch($("mb-power-sw"), !lcdOff);
    $("mb-power-txt").textContent = lcdOff ? "TẮT" : "BẬT";
    $("mb-power-pill").classList.toggle("is-off", lcdOff);
    $("mb-lcd-modes").classList.toggle("is-off", lcdOff);
    document.querySelectorAll("#mb-lcd-modes button").forEach((btn) => {
      btn.classList.toggle("active", Number(btn.dataset.mbMode) === Number(d.mode));
    });

    $("mb-brightness").value = state.cfg.brightness;
    $("mb-brightness-val").textContent = `${state.cfg.brightness}%`;
    setSwitch($("mb-standby-sw"), !!state.cfg.standby_wallpaper);
    $("mb-standby-txt").textContent = state.cfg.standby_wallpaper ? "Giữ hình nền" : "Tắt khi nghỉ";
    markMbDraftDirty(state.mbDirty);

    const body = $("mb-lcd-body");
    body.innerHTML = "";
    body.classList.toggle("mode-img", Number(d.mode) === 2);

    if (d.mode === 4) {
      // Hardware Monitor mode
      const lv = state.cfg.live;
      const theme = Number(d.theme || 0);
      const maxRows = theme === 3 ? 5 : 3;

      const wrap = document.createElement("div");
      wrap.className = "lcd-hw-grid";

      // Left: 4 portrait theme cards
      const left = document.createElement("div");
      left.innerHTML = `<div class="micro-label">COLLECTION</div><div class="thumb-strip" id="mb-hw-themes"></div>`;
      const strip = left.querySelector("#mb-hw-themes");
      for (let i = 0; i < 4; i++) {
        const b = document.createElement("button");
        b.type = "button";
        b.className = "thumb-item" + (theme === i ? " active" : "");
        b.innerHTML = `<div class="thumb-frame"><img src="/api/thumb/mb/hw/${i}" alt="Theme ${i + 1}" /></div><span class="thumb-idx">0${i + 1}</span>`;
        b.addEventListener("click", () => {
          state.mbDraft.theme = i;
          state.cfg.live.theme = i;
          api().mb_lcd_set_draft({ mode: 4, theme: i });
          markMbDraftDirty(true);
          renderMbLcdPanel();
          refreshMbLcdPreview(true);
        });
        strip.appendChild(b);
      }

      // Right: Live sensor rows
      const right = document.createElement("div");
      right.innerHTML = `<div class="lcd-feed-head">
        <span class="micro-label">LIVE FEED</span>
        <select class="glass-select" id="sel-mb-source" title="Nguồn cảm biến"></select>
        <select class="glass-select" id="sel-mb-interval" title="Nhịp cập nhật">
          <option value="0.5">0.5 s</option>
          <option value="1">1.0 s</option>
          <option value="2">2.0 s</option>
          <option value="3">3.0 s</option>
        </select>
        <button class="glass-pill pill-sm" id="btn-scan-sensors" type="button">Quét cảm biến</button>
      </div>`;

      const table = document.createElement("div");
      table.className = "sensor-table";
      const rows = lv.rows || [];
      const liveVals = (state.tel && state.tel.mb_rows) || [];

      for (let i = 0; i < maxRows; i++) {
        const r = rows[i] || { label: "", sensor: "", fmt: "{:.0f}" };
        const rowEl = document.createElement("div");
        rowEl.className = "sensor-row-item";

        const inp = document.createElement("input");
        inp.type = "text";
        inp.className = "glass-input";
        inp.placeholder = `Dòng ${i + 1}`;
        inp.value = r.label || "";
        inp.addEventListener("input", () => {
          lv.rows[i].label = inp.value;
          markMbDraftDirty(true);
        });

        const sel = buildSensorSelect(r.sensor, true);
        sel.addEventListener("change", () => {
          const row = lv.rows[i];
          const wasFps = row.sensor === FPS_KEY;
          row.sensor = sel.value;
          if (sel.value === FPS_KEY) {
            // chọn FPS: dòng chưa có tên -> "FPS"; ngoài game mặc định hiện nhiệt CPU
            if (!inp.value.trim()) { inp.value = "FPS"; row.label = "FPS"; }
            if (!row.alt_sensor) { row.alt_sensor = "[Tổng hợp] CPU Package (Tctl/Tdie)"; row.alt_label = "CPU"; }
          } else if (wasFps) {
            delete row.alt_sensor;
            delete row.alt_label;
          }
          markMbDraftDirty(true);
          if (wasFps !== (sel.value === FPS_KEY)) renderMbLcdPanel();
        });

        const valSpan = document.createElement("div");
        valSpan.className = "sensor-val-pill";
        valSpan.id = `mb-live-val-${i}`;
        valSpan.textContent = (liveVals[i] && liveVals[i][1]) || "--";

        rowEl.append(inp, sel, valSpan);
        table.appendChild(rowEl);

        // Dòng FPS: ngoài game hiện cảm biến khác (tên + cảm biến riêng)
        if (r.sensor === FPS_KEY) {
          rowEl.classList.add("has-alt");
          const altEl = document.createElement("div");
          altEl.className = "sensor-row-item sensor-row-alt";
          const altInp = document.createElement("input");
          altInp.type = "text";
          altInp.className = "glass-input";
          altInp.placeholder = "Tên";
          altInp.title = "Tên hiện trên màn khi không chơi game";
          altInp.value = r.alt_label || "";
          altInp.addEventListener("input", () => {
            lv.rows[i].alt_label = altInp.value;
            markMbDraftDirty(true);
          });
          const altSel = buildSensorSelect(r.alt_sensor || "", false);
          altSel.title = "Cảm biến hiện khi không chơi game";
          altSel.addEventListener("change", () => {
            lv.rows[i].alt_sensor = altSel.value;
            markMbDraftDirty(true);
          });
          const hint = document.createElement("div");
          hint.className = "alt-hint";
          hint.textContent = "ngoài game";
          altEl.append(altInp, altSel, hint);
          table.appendChild(altEl);
        }
      }

      const metaBar = right;
      const srcSel = metaBar.querySelector("#sel-mb-source");
      MB_SOURCE_LABELS.forEach((it) => {
        const o = document.createElement("option");
        o.value = it.val;
        o.textContent = it.label;
        if (it.val === (lv.source || "lhm")) o.selected = true;
        srcSel.appendChild(o);
      });
      srcSel.addEventListener("change", () => {
        lv.source = srcSel.value;
        markMbDraftDirty(true);
      });
      const ivSel = metaBar.querySelector("#sel-mb-interval");
      ivSel.value = String(lv.interval || 1);
      ivSel.addEventListener("change", () => {
        lv.interval = parseFloat(ivSel.value) || 1.0;
        markMbDraftDirty(true);
      });

      right.append(table);
      right.querySelector("#btn-scan-sensors").addEventListener("click", async () => {
        const res = await api().mb_lcd_scan_sensors();
        if (res && res.ok) {
          state.sensors = res.sensors || [];
          toast(`Đã quét ${state.sensors.length} cảm biến.`);
          renderMbLcdPanel();
        } else {
          toast(res?.error || "Không quét được cảm biến.", true);
        }
      });

      wrap.append(left, right);
      body.appendChild(wrap);
    } else if (d.mode === 1) {
      // Built-in wallpapers 0..5
      body.innerHTML = `<div class="micro-label">HÌNH NỀN TÍCH HỢP (0 – 5)</div><div class="thumb-strip" id="mb-walls"></div>`;
      const strip = body.querySelector("#mb-walls");
      for (let i = 0; i < 6; i++) {
        const b = document.createElement("button");
        b.type = "button";
        b.className = "thumb-item" + (Number(d.mode_index) === i ? " active" : "");
        b.innerHTML = `<div class="thumb-frame"><img src="/api/thumb/mb/wall/${i}" alt="Wall ${i}" /></div><span class="thumb-idx">0${i + 1}</span>`;
        b.addEventListener("click", () => {
          state.mbDraft.mode_index = i;
          api().mb_lcd_set_draft({ mode: 1, mode_index: i });
          markMbDraftDirty(true);
          renderMbLcdPanel();
          refreshMbLcdPreview(true);
        });
        strip.appendChild(b);
      }
    } else if (d.mode === 3) {
      // Built-in animations 0..1
      body.innerHTML = `<div class="micro-label">ANIMATION TÍCH HỢP</div><div class="thumb-strip" id="mb-anims"></div>`;
      const strip = body.querySelector("#mb-anims");
      for (let i = 0; i < 2; i++) {
        const b = document.createElement("button");
        b.type = "button";
        b.className = "thumb-item" + (Number(d.mode_index) === i ? " active" : "");
        b.innerHTML = `<div class="thumb-frame"><img src="/api/thumb/mb/anim/${i}" alt="Anim ${i}" /></div><span class="thumb-idx">0${i + 1}</span>`;
        b.addEventListener("click", () => {
          state.mbDraft.mode_index = i;
          api().mb_lcd_set_draft({ mode: 3, mode_index: i });
          markMbDraftDirty(true);
          renderMbLcdPanel();
          refreshMbLcdPreview(true);
        });
        strip.appendChild(b);
      }
    } else if (d.mode === 2) {
      // Custom slots + Upload image
      const slots = state.meta.used_slots || [];
      const ic = state.cfg.image || {};
      body.innerHTML = `
        <div class="lcd-slot-head">
          <span class="micro-label">Ô ẢNH ĐÃ LƯU TRÊN MÀN (${slots.length})</span>
          <button class="glass-pill pill-sm" id="btn-mb-del-slot" type="button">Xoá ô đang chọn</button>
          <button class="glass-pill pill-sm" id="btn-mb-clr-slots" type="button">Xoá tất cả</button>
        </div>
        <div class="thumb-strip" id="mb-slots"></div>
        <div class="upload-inline">
            <button class="glass-pill pill-sm" id="btn-mb-pick-img" type="button">Chọn ảnh...</button>
            <span class="file-chip" id="mb-img-name">${esc(ic.path ? ic.path.split(/[\\/]/).pop() : "Chưa chọn ảnh")}</span>
            <span class="muted-label">Khung:</span>
            <select class="glass-select" id="sel-mb-fit">
              <option value="cover">Cắt vừa màn</option>
              <option value="fit">Giữ toàn bộ ảnh</option>
              <option value="stretch">Kéo giãn</option>
            </select>
            <span class="muted-label">Xoay:</span>
            <select class="glass-select" id="sel-mb-rot">
              <option value="0">0°</option>
              <option value="90">90°</option>
              <option value="180">180°</option>
              <option value="270">270°</option>
            </select>
            <span class="muted-label">Ô số:</span>
            <input class="glass-input" id="inp-mb-slot" type="number" min="0" max="255" style="width:60px" value="${Number(ic.slot || 0)}" />
            <div class="spacer"></div>
            <button class="btn-garnet" id="btn-mb-upload" type="button" style="padding:7px 18px">Nạp vào ô ảnh</button>
          </div>
        <div class="progress-wrap hidden" id="mb-upload-wrap">
          <div class="progress-head"><span id="mb-upload-msg">Đang nạp...</span><span id="mb-upload-pct">0%</span></div>
          <div class="progress-bar"><div class="progress-fill" id="mb-upload-fill"></div></div>
        </div>
        <div class="lcd-drop" id="mb-img-drop"><strong>Chọn ảnh để nạp lên màn 5"</strong><span>PNG · JPG · GIF — tự cắt về 720 × 1280</span></div>
      `;
      const strip = body.querySelector("#mb-slots");
      if (!slots.length) {
        strip.innerHTML = `<span class="title-hint">Chưa có ô ảnh nào được nạp.</span>`;
      } else {
        slots.forEach((s) => {
          const b = document.createElement("button");
          b.type = "button";
          b.className = "thumb-item" + (Number(d.mode_index) === s ? " active" : "");
          b.innerHTML = `<div class="thumb-frame"><img src="/api/thumb/mb/slot/${s}?t=${Date.now()}" alt="Slot ${s}" /></div><span class="thumb-idx">Ô ${s}</span>`;
          b.addEventListener("click", () => {
            state.mbDraft.mode_index = s;
            api().mb_lcd_set_draft({ mode: 2, mode_index: s });
            markMbDraftDirty(true);
            renderMbLcdPanel();
            refreshMbLcdPreview(true);
          });
          strip.appendChild(b);
        });
      }
      body.querySelector("#sel-mb-fit").value = ic.fit || "cover";
      body.querySelector("#sel-mb-rot").value = String(ic.rotate || 0);

      body.querySelector("#mb-img-drop").addEventListener("click", () => body.querySelector("#btn-mb-pick-img").click());
      body.querySelector("#btn-mb-pick-img").addEventListener("click", async () => {
        const res = await api().mb_lcd_pick_image();
        if (res && res.ok) {
          state.cfg.image.path = res.path;
          state.mbDraft.image_path = res.path;
          body.querySelector("#mb-img-name").textContent = res.name;
          swapImg($("mb-vitrine-lcd"), `/api/preview/mb_image?path=${encodeURIComponent(res.path)}&fit=${body.querySelector("#sel-mb-fit").value}&rotate=${body.querySelector("#sel-mb-rot").value}&t=${Date.now()}`);
        }
      });
      const updateImgPreview = () => {
        if (state.cfg.image.path) {
          swapImg($("mb-vitrine-lcd"), `/api/preview/mb_image?path=${encodeURIComponent(state.cfg.image.path)}&fit=${body.querySelector("#sel-mb-fit").value}&rotate=${body.querySelector("#sel-mb-rot").value}&t=${Date.now()}`);
        }
      };
      body.querySelector("#sel-mb-fit").addEventListener("change", updateImgPreview);
      body.querySelector("#sel-mb-rot").addEventListener("change", updateImgPreview);

      body.querySelector("#btn-mb-upload").addEventListener("click", async () => {
        const opts = {
          path: state.cfg.image.path,
          fit: body.querySelector("#sel-mb-fit").value,
          rotate: Number(body.querySelector("#sel-mb-rot").value),
          slot: Number(body.querySelector("#inp-mb-slot").value || 0),
          quality: 90,
        };
        const res = await api().mb_lcd_upload_image(opts);
        if (res && res.ok) {
          toast("Bắt đầu nạp ảnh lên màn hình 5\"...");
          setTimeout(async () => {
            const b = await api().bootstrap();
            if (b && b.used_slots) {
              state.meta.used_slots = b.used_slots;
              if (state.view === "mb" && state.mbSub === "lcd") renderMbLcdPanel();
            }
          }, 3500);
        } else {
          toast(res?.error || "Không nạp được ảnh.", true);
        }
      });

      body.querySelector("#btn-mb-del-slot").addEventListener("click", async () => {
        const s = Number(d.mode_index || 0);
        const res = await api().mb_lcd_delete_slot(s);
        if (res && res.ok) {
          state.meta.used_slots = res.used_slots || [];
          toast(`Đã xoá ô ảnh ${s}.`);
          renderMbLcdPanel();
        } else {
          toast(res?.error || "Xoá ô ảnh lỗi.", true);
        }
      });

      body.querySelector("#btn-mb-clr-slots").addEventListener("click", async () => {
        const res = await api().mb_lcd_clear_slots();
        if (res && res.ok) {
          state.meta.used_slots = res.used_slots || [];
          toast("Đã xoá toàn bộ ô ảnh.");
          renderMbLcdPanel();
        } else {
          toast(res?.error || "Xoá lỗi.", true);
        }
      });
    }

    const lm = body.parentElement;
    lm.classList.toggle("pw-off", lcdOff);
    lm.querySelectorAll(".pw-veil").forEach((v) => v.remove());
    if (lcdOff) {
      const v = document.createElement("div");
      v.className = "pw-veil";
      v.innerHTML = `<span>MÀN HÌNH 5" ĐANG TẮT</span><small>Gạt công tắc hoặc chọn chế độ để bật lại · bấm Áp dụng để xác nhận</small>`;
      lm.appendChild(v);
    }

  }

  // ------------------------- MB LED -------------------------
  let ledPresetsBusy = false;

  function ensureMbTempCfg(m) {
    if (!m.temp || typeof m.temp !== "object") {
      m.temp = { colors: ["#00a0ff", "#00ff60", "#ff0030"], t_low: 45, t_high: 80, source: "cpu", alarm_flash: true };
    }
    if (!Array.isArray(m.temp.colors) || m.temp.colors.length < 3) {
      m.temp.colors = ["#00a0ff", "#00ff60", "#ff0030"];
    }
    if (m.temp.t_low == null || !Number.isFinite(Number(m.temp.t_low))) m.temp.t_low = 45;
    if (m.temp.t_high == null || !Number.isFinite(Number(m.temp.t_high))) m.temp.t_high = 80;
    if (!m.temp.source) m.temp.source = "cpu";
    if (m.temp.alarm_flash === undefined) m.temp.alarm_flash = true;
    return m.temp;
  }

  function ledTempSourceLabel(src) {
    const f = LED_TEMP_SOURCES.find((x) => x.key === src);
    return f ? f.label : "CPU";
  }

  function ledTempSourceRamLabel(src) {
    const f = LED_TEMP_SOURCES.find((x) => x.key === src);
    return f ? f.ramLabel : "CPU";
  }

  function getMbLedEffectiveMode(m) {
    if (!m) return "";
    if (m.sync) return (m.all && m.all.mode) || "";
    const ports = Object.values(m.ports || {}).filter((p) => p && !p.off);
    if (ports.some((p) => p.mode === TEMP_MODE)) return TEMP_MODE;
    if (ports.some((p) => p.mode === PRISM_MODE)) return PRISM_MODE;
    const selP = m.ports && m.ports[m.sel];
    return (selP && selP.mode) || (m.all && m.all.mode) || "";
  }

  function normHex(c) {
    return String(c || "").trim().toLowerCase();
  }

  function isLedPresetActive(preset, m) {
    if (!preset || !m || !m.sync || !m.all) return false;
    const spec = LED_PRESET_MATCH[preset.id] || {};
    const mode = preset.mode || spec.mode;
    if (!mode || m.all.mode !== mode) return false;
    const color = preset.color !== undefined ? preset.color : spec.color;
    if (color && normHex(m.all.color) !== normHex(color)) return false;
    const source = preset.source !== undefined ? preset.source : spec.source;
    if (source) {
      const curSrc = (m.temp && m.temp.source) || "cpu";
      if (curSrc !== source) return false;
    }
    return true;
  }

  async function loadLedPresets() {
    if (Array.isArray(state.ledPresets) && state.ledPresets.length) {
      renderLedPresets();
      return;
    }
    if (ledPresetsBusy) return;
    if (!api() || typeof api().led_presets !== "function") {
      state.ledPresets = null;
      renderLedPresets();
      return;
    }
    ledPresetsBusy = true;
    try {
      const res = await api().led_presets();
      if (res && res.ok && Array.isArray(res.presets) && res.presets.length) {
        state.ledPresets = res.presets;
      } else {
        state.ledPresets = null;
      }
    } catch (_) {
      state.ledPresets = null;
    } finally {
      ledPresetsBusy = false;
      if (state.view === "mb" && state.mbSub === "led") renderLedPresets();
    }
  }

  function renderLedPresets() {
    const wrap = $("mb-led-presets-wrap");
    const grid = $("mb-led-presets");
    if (!wrap || !grid) return;
    const list = state.ledPresets;
    if (!Array.isArray(list) || !list.length) {
      wrap.classList.add("hidden");
      grid.innerHTML = "";
      return;
    }
    wrap.classList.remove("hidden");
    const m = state.cfg && state.cfg.mb_led;
    grid.innerHTML = "";

    list.forEach((p) => {
      const active = isLedPresetActive(p, m);
      const isAstral = p.id === "rog_astral" || p.mode === PRISM_MODE;
      const swList = Array.isArray(p.swatch) ? p.swatch.filter(Boolean).slice(0, 3) : [];
      let swHtml = "";
      if (isAstral) {
        swHtml = `<span class="led-preset-swatch is-prism" aria-hidden="true"></span>`;
      } else if (swList.length === 1) {
        swHtml = `<span class="led-preset-swatch" style="background:${esc(swList[0])}" aria-hidden="true"></span>`;
      } else if (swList.length > 1) {
        swHtml = `<span class="led-preset-swatch is-multi" aria-hidden="true">${swList.map((c) => `<i style="background:${esc(c)}"></i>`).join("")}</span>`;
      } else {
        swHtml = `<span class="led-preset-swatch" style="background:var(--accent-hi)" aria-hidden="true"></span>`;
      }

      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "led-preset-card" + (active ? " active" : "");
      btn.dataset.presetId = p.id;
      btn.innerHTML = `
        <div class="led-preset-top">
          ${swHtml}
          <span class="led-preset-name">${esc(p.name || p.id)}</span>
        </div>
        <div class="led-preset-desc">${esc(p.desc || "")}</div>
      `;
      btn.addEventListener("click", async () => {
        try {
          if (!api() || typeof api().led_apply_preset !== "function") return;
          const res = await api().led_apply_preset(p.id);
          if (res && res.ok) {
            if (res.mb_led) state.cfg.mb_led = res.mb_led;
            if (res.ram_led) state.cfg.ram_led = res.ram_led;
            renderMbLedPanel();
            renderBoardPins();
            dockSetDirty("mb-sub-led", true);
          } else {
            toast((res && res.error) || "Không áp dụng được preset LED.", true);
          }
        } catch (e) {
          toast((e && e.message) || "Không áp dụng được preset LED.", true);
        }
      });
      grid.appendChild(btn);
    });
  }

  function updateMbLedTempPreview() {
    const m = state.cfg && state.cfg.mb_led;
    if (!m) return;
    const t = ensureMbTempCfg(m);
    const bar = $("mb-led-temp-grad");
    if (bar) {
      bar.style.background = `linear-gradient(90deg, ${t.colors[0]} 0%, ${t.colors[1]} 50%, ${t.colors[2]} 100%)`;
    }
    const loEl = $("mb-led-grad-lo");
    const hiEl = $("mb-led-grad-hi");
    if (loEl) loEl.textContent = `${t.t_low}°C`;
    if (hiEl) hiEl.textContent = `${t.t_high}°C`;

    const sample = (state.tel && state.tel.mb_temp_sample) || null;
    const hasTemp = sample && sample.temp != null && Number.isFinite(Number(sample.temp));
    const sampleSrc = (sample && sample.source) || t.source || "cpu";
    const tempNum = hasTemp ? Number(sample.temp) : null;
    const marker = $("mb-led-temp-marker");
    if (marker) {
      if (hasTemp) {
        const lo = Number(t.t_low);
        const hi = Number(t.t_high);
        const span = Math.max(0.1, hi - lo);
        const pct = Math.max(0, Math.min(100, ((tempNum - lo) / span) * 100));
        marker.style.left = `${pct.toFixed(1)}%`;
        marker.title = `${sampleSrc === "water" ? tempNum.toFixed(1) : Math.round(tempNum)}°C`;
        marker.classList.remove("hidden");
      } else {
        marker.classList.add("hidden");
      }
    }
  }

  function updateMbLedLiveTemp() {
    const m = state.cfg && state.cfg.mb_led;
    if (!m) return;
    const t = ensureMbTempCfg(m);
    const sample = (state.tel && state.tel.mb_temp_sample) || null;
    const hasTemp = sample && sample.temp != null && Number.isFinite(Number(sample.temp));
    const sampleSrc = (sample && sample.source) || t.source || "cpu";
    const sampleCol = (sample && sample.color) || "";
    const alarm = !!(sample && sample.alarm);

    const dotEl = $("mb-led-temp-dot");
    const valEl = $("mb-led-temp-val");
    const srcEl = $("mb-led-temp-src-lbl");
    const almEl = $("mb-led-temp-alarm");
    if (dotEl) {
      dotEl.style.background = alarm ? "#ff0000" : (sampleCol || t.colors[1] || "transparent");
      dotEl.classList.toggle("is-alarm", alarm);
    }
    if (valEl) {
      valEl.textContent = hasTemp
        ? `${sampleSrc === "water" ? Number(sample.temp).toFixed(1) : Math.round(Number(sample.temp))}°C`
        : "--°C";
    }
    if (srcEl) {
      srcEl.textContent = ledTempSourceLabel(sampleSrc);
    }
    if (almEl) {
      almEl.classList.toggle("hidden", !alarm);
    }
    updateMbLedTempPreview();

    // Cap nhat cham mau live tren the RAM khi dang dong bo theo nhiet do
    const rl = state.cfg && state.cfg.ram_led;
    if (rl && rl.enabled !== false && rl.sync_mb !== false && getMbLedEffectiveMode(m) === TEMP_MODE) {
      const liveColor = alarm ? "#ff0000" : (sampleCol || t.colors[1] || "var(--accent-hi)");
      const ramDot = $("ram-led-sync-dot");
      const ramTxt = $("ram-led-sync-text");
      const ramBead = $("ram-led-bead");
      if (ramDot) ramDot.style.background = liveColor;
      if (ramTxt) ramTxt.textContent = `RAM đang đổi màu theo nhiệt ${ledTempSourceRamLabel(sampleSrc)}`;
      if (ramBead) ramBead.style.background = liveColor;
    }

    // Cap nhat cham mau live tren cac port-card dang dung che do Theo nhiet do
    if (sampleCol || alarm) {
      document.querySelectorAll("#mb-led-ports .port-card[data-live-temp='1'] .color-bead").forEach((b) => {
        b.style.background = alarm ? "#ff0000" : sampleCol;
      });
    }
  }

  function renderMbLedPanel() {
    const m = state.cfg.mb_led;
    const tempCfg = ensureMbTempCfg(m);
    const sync = !!m.sync;
    const sample = (state.tel && state.tel.mb_temp_sample) || null;
    document.querySelectorAll("#mb-led-sync-seg button").forEach((b) => {
      b.classList.toggle("active", (b.dataset.sync === "1") === sync);
    });

    renderLedPresets();

    const grid = $("mb-led-ports");
    grid.innerHTML = "";
    (state.meta.mb_ports || []).forEach((metaP) => {
      const pid = metaP.id;
      const p = m.ports[pid];
      const effColor = sync ? m.all.color : p.color;
      const effMode = sync ? m.all.mode : p.mode;
      const isOff = !!p.off;
      let beadBg = isOff ? "transparent" : effColor;
      if (!isOff && effMode === PRISM_MODE) beadBg = "var(--prism-grad)";
      else if (!isOff && effMode === TEMP_MODE) beadBg = (sample && sample.alarm) ? "#ff0000" : ((sample && sample.color) || tempCfg.colors[1] || effColor);

      const card = document.createElement("div");
      card.className = "port-card" + (!sync && m.sel === pid ? " selected" : "");
      if (!isOff && effMode === TEMP_MODE) card.dataset.liveTemp = "1";
      card.innerHTML = `
        <div class="port-meta">
          <span class="color-bead" style="background:${beadBg}"></span>
          <div style="min-width:0">
            <div class="port-name">${esc(p.label || metaP.where)}</div>
            <div class="port-where">${esc(metaP.where)} · ${isOff ? "Đang tắt" : esc(effMode)}</div>
          </div>
        </div>
        <div class="port-actions">
          <button class="glass-pill pill-sm btn-flash-port" type="button">Nháy thử</button>
          <button class="watch-switch sw-emerald btn-tog-port" type="button" role="switch" aria-checked="${!isOff}"><span class="knob"></span></button>
        </div>
      `;
      card.addEventListener("click", (e) => {
        if (e.target.closest("button")) return;
        m.sel = pid;
        if (m.sync) m.sync = false;
        api().mb_led_save({ sel: pid, sync: false });
        renderMbLedPanel();
        renderBoardPins();
      });
      card.querySelector(".btn-flash-port").addEventListener("click", async () => {
        toast(`Đang nháy thử ${p.label || metaP.where}...`);
        const res = await api().mb_led_identify(pid);
        if (res && !res.ok) toast(res.error || "Đang nháy thử, chờ xong rồi thử lại.", true);
      });
      card.querySelector(".btn-tog-port").addEventListener("click", async () => {
        p.off = !p.off;
        await api().mb_led_save({ ports: { [pid]: { off: p.off } } }); dockSetDirty("mb-sub-led", true);
        renderMbLedPanel();
        renderBoardPins();
      });
      grid.appendChild(card);
    });

    // Editor
    const ed = $("mb-led-editor");
    const target = sync ? m.all : m.ports[m.sel];
    const metaSel = (state.meta.mb_ports || []).find((x) => x.id === m.sel) || {};
    const effMeta = (state.meta.mb_effects || []).find((x) => x.name === target.mode) || { has_color: target.mode !== PRISM_MODE };
    const isTemp = target.mode === TEMP_MODE;
    const isPrism = target.mode === PRISM_MODE;
    const tempSrc = tempCfg.source || "cpu";
    const alarmFlash = tempCfg.alarm_flash !== false;

    ed.innerHTML = `
      <div class="micro-label" style="margin-bottom:12px">${sync ? "CHỈNH ĐỒNG BỘ TẤT CẢ CỔNG" : `CHỈNH CỔNG: ${esc(target.label || metaSel.where || m.sel)}`}</div>
      <div class="editor-grid">
        ${!sync ? `
          <div class="field-block">
            <span class="field-label">Tên thiết bị gắn vào cổng</span>
            <input class="glass-input" id="inp-mbled-label" type="text" placeholder="Ví dụ: Block CPU, Tank nước..." value="${esc(target.label || "")}" />
          </div>
          <div class="field-block">
            <span class="field-label">Trạng thái cổng &amp; Kênh</span>
            <div class="inline-actions">
              <select class="glass-select" id="sel-mbled-plug" style="flex:1">
                <option value="none">Chưa đánh dấu</option>
                <option value="argb">Đang gắn LED</option>
              </select>
              <select class="glass-select" id="sel-mbled-ch" style="width:94px">
                ${[0, 1, 2, 3, 4, 5].map((i) => `<option value="${i}">Kênh ${i}</option>`).join("")}
              </select>
            </div>
          </div>
        ` : ""}
        <div class="field-block">
          <span class="field-label">Hiệu ứng ánh sáng</span>
          <select class="glass-select" id="sel-mbled-mode"></select>
        </div>
        <div class="field-block">
          <span class="field-label">Độ sáng (${target.brightness}%)</span>
          <div class="leica-track" style="padding-bottom:4px">
            <input type="range" id="rng-mbled-br" min="5" max="100" value="${target.brightness}" />
          </div>
        </div>
        ${(!isTemp && !isPrism && effMeta.has_color) ? `
          <div class="field-block span-2">
            <span class="field-label">Màu sắc</span>
            <div class="swatch-row">
              <input class="color-input" id="col-mbled" type="color" value="${esc(target.color || "#ff0050")}" />
              ${SWATCHES.map((sw) => `<button type="button" class="swatch-btn" data-sw="${sw}" style="background:${sw}" title="${sw}"></button>`).join("")}
            </div>
          </div>
        ` : ""}
        ${isPrism ? `
          <div class="field-block span-2">
            <span class="field-label">Xem trước hiệu ứng Lăng kính (Astral)</span>
            <div class="prism-preview-wrap" id="mb-led-prism-preview">
              <div class="prism-preview-bar" aria-hidden="true"></div>
              <div class="prism-preview-meta">
                <span>Dải màu Đỏ → Tím → Xanh chạy dọc dải LED (~4 giây/vòng)</span>
                <span>Không cần chọn màu thủ công</span>
              </div>
            </div>
          </div>
        ` : ""}
        ${isTemp ? `
          <div class="field-block span-2 mbled-temp-box">
            <div class="mbled-temp-head">
              <div class="mbled-temp-src-group">
                <span class="field-label">Nguồn nhiệt</span>
                <div class="seg-trough seg-compact mbled-temp-src-trough" id="mb-led-temp-src-seg">
                  ${LED_TEMP_SOURCES.map((s) => `<button type="button" data-tsrc="${s.key}" class="${s.key === tempSrc ? "active" : ""}">${esc(s.label)}</button>`).join("")}
                </div>
              </div>
              <div class="mbled-temp-live" id="mb-led-temp-live">
                <span class="color-bead mbled-temp-dot" id="mb-led-temp-dot"></span>
                <span class="mbled-temp-val" id="mb-led-temp-val">--°C</span>
                <span class="mbled-temp-src-lbl" id="mb-led-temp-src-lbl">${esc(ledTempSourceLabel(tempSrc))}</span>
                <span class="mbled-temp-alarm hidden" id="mb-led-temp-alarm">CẢNH BÁO NƯỚC</span>
              </div>
            </div>

            <div class="mbled-temp-grad-wrap">
              <div class="mbled-temp-grad-bar" id="mb-led-temp-grad">
                <span class="mbled-temp-marker hidden" id="mb-led-temp-marker"></span>
              </div>
              <div class="mbled-temp-grad-labels">
                <span id="mb-led-grad-lo">${tempCfg.t_low}°C</span>
                <span>Mát → Ấm → Nóng</span>
                <span id="mb-led-grad-hi">${tempCfg.t_high}°C</span>
              </div>
            </div>

            <div class="inline-actions mbled-temp-inputs">
              <span class="muted-label">Mát:</span><input class="color-input" id="col-mbt-0" type="color" value="${esc(tempCfg.colors[0])}" />
              <span class="muted-label">Ấm:</span><input class="color-input" id="col-mbt-1" type="color" value="${esc(tempCfg.colors[1])}" />
              <span class="muted-label">Nóng:</span><input class="color-input" id="col-mbt-2" type="color" value="${esc(tempCfg.colors[2])}" />
              <span class="muted-label" style="margin-left:10px">Từ</span>
              <input class="glass-input" id="inp-mbt-lo" type="number" style="width:62px" value="${tempCfg.t_low}" />
              <span class="muted-label">đến</span>
              <input class="glass-input" id="inp-mbt-hi" type="number" style="width:62px" value="${tempCfg.t_high}" />
              <span class="muted-label">°C</span>
            </div>

            ${tempSrc === "water" ? `
              <div class="mbled-temp-alarm-row">
                <div class="mbled-temp-alarm-copy">
                  <strong>Nháy đỏ khi cảnh báo nước</strong>
                  <span>LED main nháy đỏ 2 Hz và RAM chuyển đỏ đứng khi nước vượt ngưỡng cảnh báo</span>
                </div>
                <button class="watch-switch" id="sw-mbled-alarm-flash" type="button" role="switch" aria-checked="${alarmFlash}" title="Nháy đỏ khi cảnh báo nước"><span class="knob"></span></button>
              </div>
            ` : ""}
          </div>
        ` : ""}
      </div>
    `;

    const modeSel = ed.querySelector("#sel-mbled-mode");
    (state.meta.mb_effects || []).forEach((ef) => {
      const o = document.createElement("option");
      o.value = ef.name;
      o.textContent = ef.name;
      if (ef.name === target.mode) o.selected = true;
      modeSel.appendChild(o);
    });

    const persistLed = () => {
      if (sync) api().mb_led_save({ all: m.all, temp: m.temp });
      else api().mb_led_save({ ports: { [m.sel]: m.ports[m.sel] }, temp: m.temp });
      dockSetDirty("mb-sub-led", true);
      renderLedPresets();
      renderBoardPins();
    };

    if (!sync) {
      ed.querySelector("#sel-mbled-plug").value = target.plug === "none" ? "none" : "argb";
      ed.querySelector("#sel-mbled-ch").value = String(target.ch ?? metaSel.ch ?? 0);
      ed.querySelector("#inp-mbled-label").addEventListener("change", (e) => {
        target.label = e.target.value;
        if (target.label.trim() && target.plug === "none") target.plug = "argb";
        persistLed();
        renderMbLedPanel();
      });
      ed.querySelector("#sel-mbled-plug").addEventListener("change", (e) => {
        target.plug = e.target.value;
        persistLed();
      });
      ed.querySelector("#sel-mbled-ch").addEventListener("change", (e) => {
        target.ch = Number(e.target.value);
        persistLed();
      });
    }

    modeSel.addEventListener("change", () => {
      target.mode = modeSel.value;
      persistLed();
      renderMbLedPanel();
    });

    ed.querySelector("#rng-mbled-br").addEventListener("input", (e) => {
      target.brightness = Number(e.target.value);
      e.target.closest(".field-block").querySelector(".field-label").textContent = `Độ sáng (${target.brightness}%)`;
    });
    ed.querySelector("#rng-mbled-br").addEventListener("change", persistLed);

    const colInp = ed.querySelector("#col-mbled");
    if (colInp) {
      colInp.addEventListener("input", () => {
        target.color = colInp.value;
        persistLed();
      });
      ed.querySelectorAll(".swatch-btn").forEach((b) => {
        b.addEventListener("click", () => {
          target.color = b.dataset.sw;
          colInp.value = b.dataset.sw;
          persistLed();
          renderMbLedPanel();
        });
      });
    }

    if (isTemp) {
      ed.querySelectorAll("#mb-led-temp-src-seg button").forEach((b) => {
        b.addEventListener("click", async () => {
          const nextSrc = b.dataset.tsrc;
          if (!nextSrc || nextSrc === tempCfg.source) return;
          tempCfg.source = nextSrc;
          persistLed();
          renderMbLedPanel();

          try {
            if (api() && typeof api().led_temp_defaults === "function") {
              const def = await api().led_temp_defaults(nextSrc);
              if (def && def.ok && state.cfg && state.cfg.mb_led && state.cfg.mb_led.temp && state.cfg.mb_led.temp.source === nextSrc) {
                const lo = Number(def.t_low);
                const hi = Number(def.t_high);
                const cols = Array.isArray(def.colors) && def.colors.length >= 3 ? def.colors.slice(0, 3) : null;
                const ok = await askConfirm({
                  eyebrow: "THEO NHIỆT ĐỘ",
                  title: "Nạp ngưỡng và màu gợi ý cho nguồn này?",
                  message: (Number.isFinite(lo) && Number.isFinite(hi))
                    ? `Nguồn ${ledTempSourceLabel(nextSrc)}: ngưỡng ${lo}–${hi} °C cùng dải màu Mát / Ấm / Nóng gợi ý.`
                    : `Áp dụng ngưỡng nhiệt và màu gợi ý cho nguồn ${ledTempSourceLabel(nextSrc)}.`,
                  okText: "Đồng ý",
                  cancelText: "Giữ nguyên",
                });
                if (ok && state.cfg && state.cfg.mb_led && state.cfg.mb_led.temp && state.cfg.mb_led.temp.source === nextSrc) {
                  const curT = ensureMbTempCfg(state.cfg.mb_led);
                  if (Number.isFinite(lo)) curT.t_low = lo;
                  if (Number.isFinite(hi)) curT.t_high = hi;
                  if (cols) curT.colors = cols;
                  persistLed();
                  renderMbLedPanel();
                }
              }
            }
          } catch (_) {}
        });
      });

      const alarmSw = ed.querySelector("#sw-mbled-alarm-flash");
      if (alarmSw) {
        alarmSw.addEventListener("click", () => {
          tempCfg.alarm_flash = !(tempCfg.alarm_flash !== false);
          setSwitch(alarmSw, tempCfg.alarm_flash);
          persistLed();
        });
      }

      [0, 1, 2].forEach((idx) => {
        const cEl = ed.querySelector(`#col-mbt-${idx}`);
        cEl.addEventListener("input", (e) => {
          tempCfg.colors[idx] = e.target.value;
          updateMbLedTempPreview();
        });
        cEl.addEventListener("change", (e) => {
          tempCfg.colors[idx] = e.target.value;
          updateMbLedTempPreview();
          persistLed();
        });
      });
      const loInp = ed.querySelector("#inp-mbt-lo");
      const hiInp = ed.querySelector("#inp-mbt-hi");
      loInp.addEventListener("input", (e) => {
        const v = Number(e.target.value);
        if (Number.isFinite(v)) {
          tempCfg.t_low = v;
          updateMbLedTempPreview();
        }
      });
      loInp.addEventListener("change", (e) => {
        tempCfg.t_low = Number(e.target.value) || 40;
        updateMbLedTempPreview();
        persistLed();
      });
      hiInp.addEventListener("input", (e) => {
        const v = Number(e.target.value);
        if (Number.isFinite(v)) {
          tempCfg.t_high = v;
          updateMbLedTempPreview();
        }
      });
      hiInp.addEventListener("change", (e) => {
        tempCfg.t_high = Number(e.target.value) || 80;
        updateMbLedTempPreview();
        persistLed();
      });

      updateMbLedLiveTemp();
    }

    renderRamLedPanel();
  }

  // ------------------------- MB LED: RAM (ENE) -------------------------
  let ramLedInfoBusy = false;
  let ramLedSaveSeq = 0;

  async function loadRamLedInfo() {
    if (!state.cfg || !state.cfg.ram_led) return;
    if (!api() || typeof api().ram_led_info !== "function") return;
    if (ramLedInfoBusy) return;
    ramLedInfoBusy = true;
    if (!state.ramLedInfo) {
      state.ramLedInfo = { loading: true };
      if (state.view === "mb" && state.mbSub === "led") renderRamLedPanel();
    }
    try {
      const res = await api().ram_led_info();
      state.ramLedInfo = Object.assign(
        { loading: false },
        res || { ok: false, sticks: [], error: "Không nhận được phản hồi LED RAM." }
      );
    } catch (e) {
      state.ramLedInfo = {
        loading: false,
        ok: false,
        sticks: [],
        error: (e && e.message) || "Không kiểm tra được LED RAM.",
      };
    } finally {
      ramLedInfoBusy = false;
      if (state.view === "mb" && state.mbSub === "led") renderRamLedPanel();
    }
  }

  function formatRamLedStatus(info) {
    if (!info || info.loading) {
      return { dot: "dot-muted", text: "Đang kiểm tra RAM...", title: "", isErr: false };
    }
    if (info.ok) {
      const sticks = Array.isArray(info.sticks) ? info.sticks : [];
      if (sticks.length > 0) {
        const ledCounts = sticks.map((s) => Number(s.leds)).filter((n) => Number.isFinite(n) && n > 0);
        let text = `${sticks.length} thanh`;
        if (ledCounts.length === sticks.length && new Set(ledCounts).size === 1) {
          text = `${sticks.length} thanh · ${ledCounts[0]} LED/thanh`;
        } else if (ledCounts.length > 0) {
          text = `${sticks.length} thanh · ${ledCounts.reduce((a, b) => a + b, 0)} LED`;
        }
        const title = sticks
          .map((s) => [s.name, s.addr != null ? String(s.addr) : ""].filter(Boolean).join(" "))
          .filter(Boolean)
          .join(" · ");
        return { dot: "dot-emerald", text, title, isErr: false };
      }
      return {
        dot: "dot-muted",
        text: info.error || "Chưa phát hiện thanh RAM hỗ trợ LED",
        title: "",
        isErr: !!info.error,
      };
    }
    return {
      dot: "dot-champagne",
      text: info.error || "Không đọc được thông tin LED RAM",
      title: "",
      isErr: true,
    };
  }

  async function saveRamLed(patch) {
    if (!state.cfg || !state.cfg.ram_led) return;
    Object.assign(state.cfg.ram_led, patch);
    dockSetDirty("mb-sub-led", true);
    if (api() && typeof api().ram_led_save === "function") {
      const seq = ++ramLedSaveSeq;
      try {
        const res = await api().ram_led_save(patch);
        if (seq === ramLedSaveSeq && res && res.ok && res.ram_led && typeof res.ram_led === "object") {
          Object.assign(state.cfg.ram_led, res.ram_led);
        }
      } catch (_) {}
    }
  }

  function renderRamLedPanel() {
    const card = $("mb-ram-led-card");
    if (!card) return;
    const rl = state.cfg && state.cfg.ram_led;
    if (!rl || typeof rl !== "object") {
      card.classList.add("hidden");
      card.innerHTML = "";
      return;
    }
    card.classList.remove("hidden");

    const enabled = rl.enabled !== false;
    const syncMb = rl.sync_mb !== false;
    const effect = String(rl.effect || "static");
    const color = /^#[0-9a-fA-F]{6}$/.test(rl.color || "") ? rl.color : "#ff0050";
    const brightness = Math.max(0, Math.min(100, Math.round(Number(rl.brightness ?? 100))));
    const speed = Math.max(0, Math.min(4, Math.round(Number(rl.speed ?? 2))));
    const effects = (state.meta && Array.isArray(state.meta.ram_led_effects) && state.meta.ram_led_effects.length)
      ? state.meta.ram_led_effects
      : RAM_LED_EFFECTS_FALLBACK;
    const showColor = !RAM_LED_NO_COLOR.has(effect);
    const st = formatRamLedStatus(state.ramLedInfo);

    // Mau cham tron xem truoc o tieu de
    const m = state.cfg.mb_led;
    const mbMode = getMbLedEffectiveMode(m);
    const mbIsTemp = mbMode === TEMP_MODE;
    const mbIsPrism = mbMode === PRISM_MODE;
    const sample = (state.tel && state.tel.mb_temp_sample) || null;
    const tempSrc = (sample && sample.source) || (m && m.temp && m.temp.source) || "cpu";
    const tempLiveCol = (sample && sample.alarm)
      ? "#ff0000"
      : ((sample && sample.color) || (m && m.temp && m.temp.colors && m.temp.colors[1]) || "var(--accent-hi)");
    const mbColor = m ? (m.sync ? m.all.color : ((m.ports && m.ports[m.sel] && m.ports[m.sel].color) || m.all.color)) : color;
    let beadStyle = "background:transparent";
    if (enabled) {
      if (syncMb) {
        if (mbIsPrism) beadStyle = "background:var(--prism-grad)";
        else if (mbIsTemp) beadStyle = `background:${esc(tempLiveCol)}`;
        else beadStyle = `background:${esc(mbColor || "#ff0050")}`;
      }
      else if (effect === "spectrum" || effect === "rainbow") beadStyle = "background:conic-gradient(#FF0050,#FF9900,#1FD18B,#00A8FF,#9D4EDD,#FF0050)";
      else if (effect !== "off") beadStyle = `background:${esc(color)}`;
    }

    let syncStateHtml = "";
    if (syncMb && mbIsTemp) {
      syncStateHtml = `
        <div class="ram-led-sync-state" id="ram-led-sync-state">
          <span class="ram-led-live-dot" id="ram-led-sync-dot" style="background:${esc(tempLiveCol)}"></span>
          <span id="ram-led-sync-text">RAM đang đổi màu theo nhiệt ${esc(ledTempSourceRamLabel(tempSrc))}</span>
        </div>
      `;
    } else if (syncMb && mbIsPrism) {
      syncStateHtml = `
        <div class="ram-led-sync-state is-prism" id="ram-led-sync-state">
          <span class="ram-led-live-dot is-prism" id="ram-led-sync-dot"></span>
          <span id="ram-led-sync-text">RAM chạy theo hiệu ứng Lăng kính</span>
        </div>
      `;
    }

    // Dong bo: hieu ung tho/nhay cua main chay theo toc do co dinh cua firmware Aura, con RAM (ENE)
    // co toc do rieng -> cho chinh "Nhip RAM" de khop voi main (chi hien voi hieu ung co nhip).
    const mbHasTempo = !!mbMode && !["Static", TEMP_MODE, PRISM_MODE, "off", "Tắt"].includes(mbMode);
    const syncSpeedHtml = (syncMb && mbHasTempo) ? `
          <div class="field-block ram-led-sync-speed">
            <span class="field-label">Nhịp RAM (<span id="ram-led-spd-val">${esc(RAM_LED_SPEED_LABELS[speed] || String(speed))}</span>)</span>
            <div class="leica-track">
              <input type="range" id="rng-ram-led-spd" min="0" max="4" step="1" value="${speed}" />
              <div class="leica-ticks" aria-hidden="true"></div>
            </div>
            <div class="ram-led-scale"><span>Nhanh</span><span>Chậm</span></div>
            <span class="muted-label">Main nhịp cố định theo firmware; kéo cho RAM thở/nháy khớp với main rồi bấm Áp dụng.</span>
          </div>` : "";

    card.innerHTML = `
      <div class="panel-head-row ram-led-head">
        <div>
          <div class="micro-label">MEMORY RGB &nbsp;&middot;&nbsp; DDR5</div>
          <div class="panel-title-row">
            <span class="color-bead" id="ram-led-bead" style="${beadStyle}"></span>
            <h3>LED RAM</h3>
            <span class="ram-led-status${st.isErr ? " is-err" : ""}"${st.title ? ` title="${esc(st.title)}"` : ""}>
              <span class="dot ${st.dot}"></span>
              <span>${esc(st.text)}</span>
            </span>
          </div>
        </div>
        <div class="lcd-power-pill${enabled ? "" : " is-off"}" id="ram-led-power-pill">
          <b id="ram-led-power-txt">${enabled ? "BẬT" : "TẮT"}</b>
          <button class="watch-switch sw-emerald" id="sw-ram-led-enabled" type="button" role="switch" aria-checked="${enabled}" title="Bật / tắt LED RAM"><span class="knob"></span></button>
        </div>
      </div>

      <div class="ram-led-body${enabled ? "" : " is-disabled"}">
        <div class="ram-led-sync-row">
          <div class="ram-led-sync-copy">
            <strong>Đồng bộ theo LED main</strong>
            <span>${syncMb ? "RAM theo hiệu ứng LED main" : "Tuỳ chỉnh hiệu ứng, màu sắc và tốc độ riêng cho thanh RAM"}</span>
          </div>
          <button class="watch-switch sw-emerald" id="sw-ram-led-sync" type="button" role="switch" aria-checked="${syncMb}" title="Đồng bộ theo LED main"><span class="knob"></span></button>
        </div>
        ${syncStateHtml}

        ${syncMb ? syncSpeedHtml : `
          <div class="hairline hairline-tight"></div>
          <div class="editor-grid ram-led-controls">
            <div class="field-block span-2">
              <span class="field-label">Hiệu ứng ánh sáng</span>
              <div class="seg-trough seg-compact ram-led-effects" id="ram-led-effect-seg">
                ${effects.map((ef) => `<button type="button" data-ef="${esc(ef.key)}" class="${ef.key === effect ? "active" : ""}">${esc(ef.label)}</button>`).join("")}
              </div>
            </div>

            ${showColor ? `
              <div class="field-block span-2">
                <span class="field-label">Màu sắc</span>
                <div class="swatch-row">
                  <input class="color-input" id="col-ram-led" type="color" value="${esc(color)}" />
                  <span class="ram-led-hex" id="ram-led-hex">${esc(color.toUpperCase())}</span>
                  ${SWATCHES.map((sw) => `<button type="button" class="swatch-btn" data-sw="${sw}" style="background:${sw}" title="${sw}"></button>`).join("")}
                </div>
              </div>
            ` : ""}

            <div class="field-block">
              <span class="field-label">Độ sáng (<span id="ram-led-br-val">${brightness}%</span>)</span>
              <div class="leica-track">
                <input type="range" id="rng-ram-led-br" min="0" max="100" step="1" value="${brightness}" />
                <div class="leica-ticks" aria-hidden="true"></div>
              </div>
              <div class="ram-led-scale"><span>0%</span><span>100%</span></div>
            </div>

            <div class="field-block">
              <span class="field-label">Tốc độ (<span id="ram-led-spd-val">${esc(RAM_LED_SPEED_LABELS[speed] || String(speed))}</span>)</span>
              <div class="leica-track">
                <input type="range" id="rng-ram-led-spd" min="0" max="4" step="1" value="${speed}" />
                <div class="leica-ticks" aria-hidden="true"></div>
              </div>
              <div class="ram-led-scale"><span>Nhanh</span><span>Chậm</span></div>
            </div>
          </div>
        `}
      </div>
    `;

    card.querySelector("#sw-ram-led-enabled").addEventListener("click", () => {
      saveRamLed({ enabled: !enabled });
      renderRamLedPanel();
    });

    card.querySelector("#sw-ram-led-sync").addEventListener("click", () => {
      if (!enabled) return;
      saveRamLed({ sync_mb: !syncMb });
      renderRamLedPanel();
    });

    if (!syncMb) {
      card.querySelectorAll("#ram-led-effect-seg button").forEach((b) => {
        b.addEventListener("click", () => {
          if (!enabled) return;
          saveRamLed({ effect: b.dataset.ef });
          renderRamLedPanel();
        });
      });

      const colInp = card.querySelector("#col-ram-led");
      if (colInp) {
        const updateColUi = (val) => {
          const hex = card.querySelector("#ram-led-hex");
          if (hex) hex.textContent = val.toUpperCase();
          const bead = card.querySelector("#ram-led-bead");
          if (bead && enabled) bead.style.background = val;
        };
        colInp.addEventListener("input", () => {
          updateColUi(colInp.value);
          saveRamLed({ color: colInp.value });
        });
        card.querySelectorAll(".swatch-btn").forEach((b) => {
          b.addEventListener("click", () => {
            if (!enabled) return;
            colInp.value = b.dataset.sw;
            updateColUi(b.dataset.sw);
            saveRamLed({ color: b.dataset.sw });
          });
        });
      }

      const brRng = card.querySelector("#rng-ram-led-br");
      if (brRng) {
        brRng.addEventListener("input", () => {
          const v = Number(brRng.value);
          rl.brightness = v;
          const lbl = card.querySelector("#ram-led-br-val");
          if (lbl) lbl.textContent = `${v}%`;
          dockSetDirty("mb-sub-led", true);
        });
        brRng.addEventListener("change", () => {
          saveRamLed({ brightness: Number(brRng.value) });
        });
      }

      bindRamSpeed();
    }
    if (syncMb) bindRamSpeed();

    function bindRamSpeed() {
      const spdRng = card.querySelector("#rng-ram-led-spd");
      if (spdRng) {
        spdRng.addEventListener("input", () => {
          const v = Number(spdRng.value);
          rl.speed = v;
          const lbl = card.querySelector("#ram-led-spd-val");
          if (lbl) lbl.textContent = RAM_LED_SPEED_LABELS[v] || String(v);
          dockSetDirty("mb-sub-led", true);
        });
        spdRng.addEventListener("change", () => {
          saveRamLed({ speed: Number(spdRng.value) });
        });
      }
    }
  }

  // ------------------------- MB FAN: Nuoc lam mat (T_Sensor) -------------------------
  const WATER_DEFAULT_CURVE_FALLBACK = {
    points: [[28, 30], [31, 40], [34, 55], [37, 75], [40, 100]],
    hyst: 1.0,
  };

  const water = {
    info: null,
    pollTimer: null,
    inFlight: false,
    saveSeq: 0,
    lastPressureThr: -50,
    curveAsked: new Set(),
    domBuilt: false,
    srcSig: "",
  };

  function waterHasCfg() {
    return !!(state.cfg && state.cfg.water && typeof state.cfg.water === "object");
  }

  function waterTempLevel(temp) {
    if (temp == null || !Number.isFinite(Number(temp))) return "none";
    const t = Number(temp);
    if (t < 33) return "cool";
    if (t <= 38) return "warm";
    return "hot";
  }

  function waterTempColor(level) {
    if (level === "cool") return "var(--water-cool)";
    if (level === "warm") return "var(--water-warm)";
    if (level === "hot") return "var(--water-hot)";
    return "var(--ice)";
  }

  function formatWaterAlarm(alarm) {
    if (alarm == null || alarm === false || alarm === "") return null;
    let kind = "";
    let msg = "";
    if (Array.isArray(alarm)) {
      kind = String(alarm[0] || "");
      msg = String(alarm[1] || "");
    } else if (typeof alarm === "object") {
      kind = String(alarm.type || alarm.kind || alarm.code || "");
      msg = String(alarm.message || alarm.msg || alarm.text || alarm.desc || alarm.detail || "");
    } else {
      const s = String(alarm).trim();
      const m = s.match(/^(temp|pressure)\s*[:\-–—]\s*(.+)$/i);
      if (m) {
        kind = m[1].toLowerCase();
        msg = m[2].trim();
      } else if (/^(temp|pressure)$/i.test(s)) {
        kind = s.toLowerCase();
      } else {
        msg = s;
      }
    }
    const title = kind === "temp"
      ? "Cảnh báo nhiệt độ nước"
      : kind === "pressure"
        ? "Cảnh báo áp suất LEAKSHIELD"
        : "Cảnh báo nước làm mát";
    if (!msg) {
      msg = kind === "temp"
        ? "Nhiệt độ nước đang vượt ngưỡng cảnh báo."
        : kind === "pressure"
          ? "Áp suất vòng nước vượt ngưỡng cảnh báo."
          : "Kiểm tra hệ thống tản nhiệt nước.";
    }
    return { kind, title, msg };
  }

  async function saveWater(patch, applyNow = false) {
    if (!waterHasCfg()) return;
    Object.assign(state.cfg.water, patch);
    if (!applyNow) dockSetDirty("mb-sub-fan", true);
    if (api() && typeof api().water_save === "function") {
      const seq = ++water.saveSeq;
      try {
        const res = await api().water_save(patch, applyNow);
        if (seq === water.saveSeq && res && res.ok && res.water && typeof res.water === "object") {
          Object.assign(state.cfg.water, res.water);
        }
      } catch (_) {}
    }
  }

  async function waterFetchInfo() {
    if (!waterHasCfg()) return;
    if (!api() || typeof api().water_info !== "function") return;
    if (water.inFlight) return;
    water.inFlight = true;
    try {
      const res = await api().water_info();
      if (res && typeof res === "object") {
        water.info = res;
      }
    } catch (e) {
      water.info = Object.assign({}, water.info || {}, {
        ok: false,
        error: (e && e.message) || "Không đọc được dữ liệu nước làm mát.",
      });
    } finally {
      water.inFlight = false;
      if (state.view === "mb" && state.mbSub === "fan") {
        renderWaterPanel();
        if (!state.activeDrag && state.cfg && state.cfg.mb_fan) {
          const fc = state.cfg.mb_fan;
          const c = fc.channels && fc.channels[String(fc.sel || "0")];
          if (c && c.mode === "curve" && c.source === "water") {
            const fullBox = $("mb-full-curve");
            if (fullBox) {
              renderFanCurveSvg(fullBox, c, getLiveTempForSource("water"), true, (pts) => {
                c.points = pts;
                fc.preset = "";
                api().mb_fan_save({ preset: "", channels: { [String(fc.sel)]: { points: pts } } });
                dockSetDirty("mb-sub-fan", true);
              });
            }
          }
        }
      }
    }
  }

  function waterStartPoll() {
    waterStopPoll();
    if (!waterHasCfg()) return;
    water.pollTimer = setInterval(() => {
      if (state.view !== "mb" || state.mbSub !== "fan" || !waterHasCfg()) {
        waterStopPoll();
        return;
      }
      if (state.hidden || document.hidden) return;
      waterFetchInfo();
    }, 2000);
  }

  function waterStopPoll() {
    if (water.pollTimer) {
      clearInterval(water.pollTimer);
      water.pollTimer = null;
    }
  }

  function waterEnter() {
    if (!waterHasCfg()) {
      waterStopPoll();
      renderWaterPanel();
      return;
    }
    renderWaterPanel();
    waterFetchInfo();
    waterStartPoll();
  }

  function waterLeave() {
    waterStopPoll();
  }

  function ensureWaterDom(card) {
    if (water.domBuilt && card.querySelector("#water-temp-val")) return;
    water.domBuilt = true;
    water.srcSig = "";
    card.innerHTML = `
      <div class="panel-head-row water-head">
        <div>
          <div class="micro-label">LIQUID COOLING &nbsp;&middot;&nbsp; T_SENSOR</div>
          <div class="panel-title-row">
            <h3>Nước làm mát</h3>
            <span class="water-status-pill" id="water-status-pill">
              <span class="dot dot-muted" id="water-status-dot"></span>
              <span id="water-status-txt">Đang đọc...</span>
            </span>
          </div>
        </div>
      </div>

      <div class="water-alarm-banner hidden" id="water-alarm-banner" role="alert">
        <span class="dot dot-garnet"></span>
        <div class="water-alarm-copy">
          <strong id="water-alarm-title">Cảnh báo nước làm mát</strong>
          <span id="water-alarm-msg"></span>
        </div>
      </div>

      <div class="water-hwinfo-note hidden" id="water-hwinfo-note">
        <strong>Chưa phát hiện HWiNFO:</strong>
        <span>Hãy mở HWiNFO64 (chế độ Sensors-only), vào <b>Settings</b> → bật <b>Shared Memory Support</b>, hoặc bật <b>HWiNFO Gadget / registry</b> cho cảm biến T_Sensor.</span>
      </div>

      <div class="water-top-grid">
        <div class="water-temp-box">
          <div class="micro-label">NHIỆT ĐỘ NƯỚC</div>
          <div class="water-temp-val" id="water-temp-val">--<small>°C</small></div>
          <div class="water-temp-sub" id="water-temp-sub">Tự động (T_Sensor)</div>
          <div class="water-temp-range" id="water-temp-range">Thấp nhất --° &middot; Cao nhất --°</div>
        </div>
        <div class="water-chart-box">
          <div class="water-chart-head">
            <span class="micro-label">BIỂU ĐỒ NHIỆT NƯỚC (10 PHÚT)</span>
            <span class="water-chart-thr" id="water-chart-thr"></span>
          </div>
          <div id="water-chart-svg"></div>
        </div>
      </div>

      <div class="water-bottom-grid">
        <div class="water-cfg-box">
          <div class="micro-label">NGUỒN &amp; NGƯỠNG CẢNH BÁO</div>
          <div class="water-cfg-rows">
            <div class="water-cfg-row">
              <label class="field-label" for="sel-water-source">Nguồn nhiệt độ</label>
              <select class="glass-select water-src-select" id="sel-water-source">
                <option value="auto">Tự động (T_Sensor)</option>
              </select>
            </div>
            <div class="water-cfg-row">
              <label class="field-label" for="inp-water-alarm-temp">Cảnh báo nhiệt</label>
              <div class="water-num-group">
                <input class="glass-input water-num-inp" id="inp-water-alarm-temp" type="number" min="25" max="70" step="0.5" value="40" />
                <span class="muted-label">°C</span>
              </div>
            </div>
          </div>
        </div>
      </div>
    `;

    const srcSel = card.querySelector("#sel-water-source");
    srcSel.addEventListener("change", async () => {
      if (!waterHasCfg()) return;
      await saveWater({ source: srcSel.value });
      renderWaterPanel();
      waterFetchInfo();
    });

    const tempInp = card.querySelector("#inp-water-alarm-temp");
    tempInp.addEventListener("change", () => {
      if (!waterHasCfg()) return;
      const raw = parseFloat(tempInp.value);
      const val = Number.isFinite(raw) ? Math.max(25, Math.min(70, Math.round(raw * 10) / 10)) : Number(state.cfg.water.alarm_temp ?? 40);
      tempInp.value = String(val);
      saveWater({ alarm_temp: val });
      renderWaterPanel();
    });

    const chartBox = card.querySelector("#water-chart-svg");
    if (chartBox && typeof ResizeObserver !== "undefined") {
      new ResizeObserver(() => {
        if (state.view === "mb" && state.mbSub === "fan" && waterHasCfg()) {
          const info = water.info || {};
          renderWaterChart(info.history, state.cfg.water.alarm_temp, waterTempLevel(info.temp));
        }
      }).observe(chartBox);
    }
  }

  function renderWaterChart(history, alarmTemp, level) {
    const box = $("water-chart-svg");
    if (!box) return;
    const raw = Array.isArray(history) ? history : [];
    const pts = [];
    for (let i = 0; i < raw.length; i++) {
      const it = raw[i];
      if (Array.isArray(it) && it.length >= 2) {
        const ts = Number(it[0]);
        const tp = Number(it[1]);
        if (Number.isFinite(ts) && Number.isFinite(tp)) {
          pts.push([ts > 1e11 ? ts / 1000 : ts, tp]);
        }
      } else if (typeof it === "number" && Number.isFinite(it)) {
        pts.push([i, it]);
      }
    }
    if (pts.length < 2) {
      box.innerHTML = `<div class="water-chart-wait">Đang gom dữ liệu nhiệt độ nước...</div>`;
      return;
    }

    const W = Math.max(240, Math.round(box.clientWidth || 440));
    const H = 104;
    const temps = pts.map((p) => p[1]);
    const thr = alarmTemp != null && Number.isFinite(Number(alarmTemp)) ? Number(alarmTemp) : null;
    const lo = Math.min(24, ...temps) - 2;
    const hi = Math.max(40, thr != null ? thr + 2 : 40, ...temps) + 2;
    const spanY = Math.max(1, hi - lo);
    const tEnd = pts[pts.length - 1][0];
    const tFirst = pts[0][0];
    const spanT = tEnd - tFirst;
    const useTime = spanT > 0;
    const winStart = useTime ? (spanT > 600 ? tFirst : tEnd - 600) : 0;
    const winSpan = useTime ? Math.max(1, tEnd - winStart) : Math.max(1, pts.length - 1);

    const xOf = (p, i) => useTime ? ((p[0] - winStart) / winSpan) * W : (i / winSpan) * W;
    const yOf = (t) => H - ((t - lo) / spanY) * H;

    const coords = pts.map((p, i) => [Math.max(0, Math.min(W, xOf(p, i))), Math.max(2, Math.min(H - 2, yOf(p[1])))]);
    const lineD = coords.map((c, i) => `${i === 0 ? "M" : "L"}${c[0].toFixed(1)} ${c[1].toFixed(1)}`).join(" ");
    const x0 = coords[0][0].toFixed(1);
    const xLast = coords[coords.length - 1][0].toFixed(1);
    const yLast = coords[coords.length - 1][1].toFixed(1);
    const strokeCol = waterTempColor(level);

    let thrHtml = "";
    if (thr != null && thr >= lo && thr <= hi) {
      const ty = yOf(thr).toFixed(1);
      thrHtml = `
        <line x1="0" x2="${W}" y1="${ty}" y2="${ty}" stroke="var(--accent-2)" stroke-dasharray="4 4" opacity="0.85"/>
        <text x="${W - 4}" y="${Math.max(11, Number(ty) - 4).toFixed(1)}" text-anchor="end" font-size="10" fill="var(--accent-2)">Cảnh báo ${thr.toFixed(0)}°C</text>
      `;
    }

    box.innerHTML = `<svg width="${W}" height="${H + 18}" viewBox="0 0 ${W} ${H + 18}" style="display:block;width:100%">
      <defs>
        <linearGradient id="waterg" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stop-color="${strokeCol}" stop-opacity="0.30"/>
          <stop offset="100%" stop-color="${strokeCol}" stop-opacity="0"/>
        </linearGradient>
      </defs>
      ${thrHtml}
      <path d="${lineD} L ${xLast} ${H} L ${x0} ${H} Z" fill="url(#waterg)"/>
      <path d="${lineD}" fill="none" stroke="${strokeCol}" stroke-width="2" stroke-linejoin="round" stroke-linecap="round"/>
      <circle cx="${xLast}" cy="${yLast}" r="3.5" fill="${strokeCol}"/>
      <text x="0" y="${H + 14}" font-size="10" fill="currentColor" opacity="0.5">10 phút trước</text>
      <text x="${W}" y="${H + 14}" font-size="10" text-anchor="end" fill="currentColor" opacity="0.5">bây giờ</text>
    </svg>`;
  }

  function renderWaterPanel() {
    const card = $("mb-water-card");
    if (!card) return;
    if (!waterHasCfg()) {
      card.classList.add("hidden");
      card.innerHTML = "";
      water.domBuilt = false;
      return;
    }
    card.classList.remove("hidden");
    ensureWaterDom(card);

    const wc = state.cfg.water;
    const info = water.info;
    const hasTemp = info && info.temp != null && Number.isFinite(Number(info.temp));
    const level = hasTemp ? waterTempLevel(info.temp) : "none";

    // Status pill
    const stDot = $("water-status-dot");
    const stTxt = $("water-status-txt");
    if (stDot && stTxt) {
      if (!info) {
        stDot.className = "dot dot-muted";
        stTxt.textContent = "Đang đọc cảm biến...";
      } else if (info.hwinfo === false && !hasTemp) {
        stDot.className = "dot dot-champagne";
        stTxt.textContent = "Chưa mở HWiNFO";
      } else if (hasTemp) {
        stDot.className = "dot " + (level === "hot" ? "dot-garnet" : level === "warm" ? "dot-champagne" : "dot-emerald");
        stTxt.textContent = (wc.source && wc.source !== "auto") ? "Cảm biến tuỳ chọn" : "T_Sensor · HWiNFO";
      } else {
        stDot.className = "dot dot-muted";
        stTxt.textContent = info.error || "Chưa có dữ liệu nhiệt";
      }
    }

    // Bang canh bao chi hien canh bao nhiet nuoc
    const alarmObj = formatWaterAlarm(info && info.alarm);
    const showAlarm = !!(alarmObj && alarmObj.kind !== "pressure");
    const alarmEl = $("water-alarm-banner");
    if (alarmEl) {
      alarmEl.classList.toggle("hidden", !showAlarm);
      if (showAlarm) {
        $("water-alarm-title").textContent = alarmObj.title;
        $("water-alarm-msg").textContent = alarmObj.msg;
      }
    }

    // HWiNFO notice
    const hwEl = $("water-hwinfo-note");
    if (hwEl) {
      hwEl.classList.toggle("hidden", !(info && info.hwinfo === false));
    }

    // Big water temp readout
    const tempValEl = $("water-temp-val");
    if (tempValEl) {
      tempValEl.className = "water-temp-val" + (level !== "none" ? ` temp-${level}` : "");
      tempValEl.innerHTML = hasTemp
        ? `${Number(info.temp).toFixed(1)}<small>°C</small>`
        : `--<small>°C</small>`;
    }
    const tempSubEl = $("water-temp-sub");
    if (tempSubEl) {
      const keyTxt = (info && info.temp_key) || (wc.source && wc.source !== "auto" ? wc.source : "Tự động (T_Sensor)");
      tempSubEl.textContent = keyTxt;
      tempSubEl.title = keyTxt;
    }

    // 10-min history min/max & SVG chart
    const hist = (info && Array.isArray(info.history)) ? info.history : [];
    const histTemps = hist
      .map((it) => (Array.isArray(it) ? Number(it[1]) : Number(it)))
      .filter((v) => Number.isFinite(v));
    const rangeEl = $("water-temp-range");
    if (rangeEl) {
      if (histTemps.length) {
        const mn = Math.min(...histTemps).toFixed(1);
        const mx = Math.max(...histTemps).toFixed(1);
        rangeEl.textContent = `Thấp nhất ${mn}° · Cao nhất ${mx}°`;
      } else {
        rangeEl.textContent = "Thấp nhất --° · Cao nhất --°";
      }
    }
    const thrLabel = $("water-chart-thr");
    if (thrLabel) {
      thrLabel.textContent = wc.alarm_temp != null ? `Ngưỡng ${Number(wc.alarm_temp).toFixed(1)}°C` : "";
    }
    renderWaterChart(hist, wc.alarm_temp, level);

    // Config: source select (do not rebuild while focused)
    const srcSel = $("sel-water-source");
    if (srcSel && document.activeElement !== srcSel) {
      const curSrc = String(wc.source || "auto");
      const list = (info && Array.isArray(info.temp_sources)) ? info.temp_sources : [];
      const sig = curSrc + "|" + list.map((s) => `${s.key}=${s.label || ""}:${s.value ?? ""}`).join(";");
      if (water.srcSig !== sig) {
        water.srcSig = sig;
        srcSel.innerHTML = "";
        const optAuto = document.createElement("option");
        optAuto.value = "auto";
        optAuto.textContent = "Tự động (T_Sensor)";
        srcSel.appendChild(optAuto);

        let foundCur = curSrc === "auto";
        list.forEach((s) => {
          if (!s || !s.key) return;
          const o = document.createElement("option");
          o.value = String(s.key);
          const vTxt = s.value != null && Number.isFinite(Number(s.value)) ? ` (${Number(s.value).toFixed(1)}°C)` : "";
          o.textContent = `${s.label || s.key}${vTxt}`;
          if (String(s.key) === curSrc) foundCur = true;
          srcSel.appendChild(o);
        });
        if (!foundCur && curSrc) {
          const o = document.createElement("option");
          o.value = curSrc;
          o.textContent = curSrc;
          srcSel.appendChild(o);
        }
      }
      srcSel.value = curSrc;
    }

    // Config: alarm temp
    const tempInp = $("inp-water-alarm-temp");
    if (tempInp && document.activeElement !== tempInp) {
      tempInp.value = wc.alarm_temp != null ? String(wc.alarm_temp) : "40";
    }
  }

  // ------------------------- MB FAN -------------------------
  function getFanSources() {
    const base = (state.meta && Array.isArray(state.meta.fan_sources))
      ? state.meta.fan_sources.map((s) => ({ key: s.key, label: s.label }))
      : [];
    if (!waterHasCfg()) {
      return base.filter((s) => s.key !== "water");
    }
    const existing = base.find((s) => s.key === "water");
    if (existing) {
      if (!existing.label) existing.label = "Nước làm mát (T_Sensor)";
      return base;
    }
    return [...base, { key: "water", label: "Nước làm mát (T_Sensor)" }];
  }

  function getLiveTempForSource(source) {
    const t = state.tel || {};
    if (source === "water") {
      if (water.info && water.info.temp != null) return Number(water.info.temp);
      if (t.water_temp != null) return Number(t.water_temp);
      if (t.fan_temps && t.fan_temps.water != null) return Number(t.fan_temps.water);
      return null;
    }
    if (source === "ssd") {
      return (t.fan_temps && t.fan_temps.ssd != null) ? Number(t.fan_temps.ssd) : null;
    }
    if (source === "gpu") return t.gpu_temp;
    if (source === "ram") return t.ram_temp;
    if (source === "max") {
      const vals = [t.cpu_temp, t.gpu_temp].filter((v) => v != null);
      return vals.length ? Math.max(...vals) : null;
    }
    return t.cpu_temp;
  }

  function evalFanCurve(points, temp, floor) {
    if (!points || !points.length) return Math.max(floor, 50);
    if (temp == null) return Math.max(floor, points[0][1]);
    if (temp <= points[0][0]) return Math.max(floor, points[0][1]);
    if (temp >= points[points.length - 1][0]) return Math.max(floor, points[points.length - 1][1]);
    for (let i = 0; i < points.length - 1; i++) {
      const [t0, p0] = points[i];
      const [t1, p1] = points[i + 1];
      if (temp <= t1) {
        const k = (temp - t0) / Math.max(0.1, t1 - t0);
        return Math.max(floor, Math.round(p0 + k * (p1 - p0)));
      }
    }
    return Math.max(floor, points[points.length - 1][1]);
  }

  function renderMbFanPanel() {
    renderWaterPanel();
    const fc = state.cfg.mb_fan;
    $("chk-fan-hide-zero").checked = !!fc.hide_zero;
    $("chk-fan-restore-exit").checked = !!fc.restore_on_exit;

    document.querySelectorAll("#mb-fan-presets button").forEach((b) => {
      b.classList.toggle("active", fc.preset === b.dataset.preset);
    });

    const strip = $("mb-fan-channels");
    strip.innerHTML = "";
    const snaps = (state.tel && state.tel.fan_snap) || [];
    const snapMap = new Map(snaps.map((s) => [s.id, s]));
    const modeLabel = { bios: "BIOS", fixed: "Cố định", curve: "Đường cong" };

    const cids = Object.keys(fc.channels).sort((a, b) => Number(a) - Number(b));
    let visibleCids = cids.filter((cid) => {
      if (!fc.hide_zero || !snaps.length) return true;
      const s = snapMap.get(cid);
      return !s || s.rpm > 0 || cid === String(fc.sel);
    });
    if (!visibleCids.length) visibleCids = cids.slice(0, 4);

    visibleCids.forEach((cid) => {
      const c = fc.channels[cid];
      const s = snapMap.get(cid);
      const spot = (state.meta.fan_spots || []).find((x) => x.id === c.spot);
      const name = (c.label && c.label.trim()) || (spot ? spot.title : `Quạt #${Number(cid) + 1}`);
      const rpm = s ? Math.round(s.rpm) : "--";
      const pct = s ? Math.round(s.pwm) : "--";

      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "fan-card" + (String(fc.sel) === cid ? " selected" : "");
      btn.dataset.cid = cid;
      btn.innerHTML = `
        <div class="fan-card-top">
          <span class="fan-card-name">${esc(name)}</span>
          <span class="fan-mode-tag">${modeLabel[c.mode] || "BIOS"}</span>
        </div>
        <div class="fan-card-rpm" id="fan-rpm-${cid}">${rpm} <span style="font-size:11px;color:var(--text-muted)">RPM</span></div>
        <div class="fan-card-sub" id="fan-sub-${cid}"><span id="fan-pct-${cid}">${pct}%</span> · ${esc(spot ? spot.where : "")}</div>
      `;
      btn.addEventListener("click", () => {
        fc.sel = cid;
        api().mb_fan_save({ sel: cid });
        renderMbFanPanel();
        renderBoardPins();
      });
      strip.appendChild(btn);
    });

    // Selected channel editor
    const cid = String(fc.sel || "0");
    const c = fc.channels[cid] || fc.channels["0"];
    const ed = $("mb-fan-editor");
    const floor = c.pump ? Number(c.min_pct || 30) : 0;

    ed.innerHTML = `
      <div class="editor-grid" style="margin-bottom:14px">
        <div class="field-block">
          <span class="field-label">Tên quạt / bơm</span>
          <input class="glass-input" id="inp-fan-name" type="text" placeholder="Ví dụ: Quạt két trên, Bơm D5..." value="${esc(c.label || "")}" />
        </div>
        <div class="field-block">
          <span class="field-label">Vị trí đầu cắm trên main</span>
          <div class="inline-actions">
            <select class="glass-select" id="sel-fan-spot" style="flex:1"></select>
            <button class="glass-pill pill-sm" id="btn-fan-test" type="button">Chạy thử 75% (3s)</button>
          </div>
        </div>
      </div>

      <div class="inline-actions" style="justify-content:space-between;margin-bottom:14px">
        <div class="seg-trough seg-3 seg-compact" id="fan-mode-seg" style="width:360px">
          <button type="button" data-fmode="bios">Mặc định BIOS</button>
          <button type="button" data-fmode="fixed">Cố định (%)</button>
          <button type="button" data-fmode="curve">Đường cong nhiệt độ</button>
        </div>
        <div class="inline-actions">
          <label class="check-pill">
            <input type="checkbox" id="chk-fan-pump" ${c.pump ? "checked" : ""} />
            <span>Kênh bơm nước (tối thiểu</span>
          </label>
          <input class="glass-input" id="inp-fan-min" type="number" min="15" max="60" style="width:58px" value="${c.min_pct || 30}" ${c.pump ? "" : "disabled"} />
          <span class="muted-label">%)</span>
        </div>
      </div>

      <div id="fan-mode-body"></div>
    `;

    const spotSel = ed.querySelector("#sel-fan-spot");
    (state.meta.fan_spots || []).forEach((sp) => {
      const o = document.createElement("option");
      o.value = sp.id;
      o.textContent = `${sp.title} (${sp.where})`;
      if (sp.id === c.spot) o.selected = true;
      spotSel.appendChild(o);
    });

    ed.querySelectorAll("#fan-mode-seg button").forEach((b) => {
      b.classList.toggle("active", b.dataset.fmode === c.mode);
      b.addEventListener("click", () => {
        c.mode = b.dataset.fmode;
        fc.preset = "";
        api().mb_fan_save({ preset: "", channels: { [cid]: { mode: c.mode } } }); dockSetDirty("mb-sub-fan", true);
        renderMbFanPanel();
      });
    });

    ed.querySelector("#inp-fan-name").addEventListener("change", (e) => {
      c.label = e.target.value;
      api().mb_fan_save({ channels: { [cid]: { label: c.label } } });
      renderMbFanPanel();
      renderBoardPins();
    });
    spotSel.addEventListener("change", () => {
      c.spot = spotSel.value;
      api().mb_fan_save({ channels: { [cid]: { spot: c.spot } } });
      renderMbFanPanel();
      renderBoardPins();
    });
    ed.querySelector("#btn-fan-test").addEventListener("click", async () => {
      toast("Đang chạy thử tốc độ 75% trong 3 giây...");
      await api().mb_fan_identify(cid);
    });
    ed.querySelector("#chk-fan-pump").addEventListener("change", (e) => {
      c.pump = e.target.checked;
      api().mb_fan_save({ channels: { [cid]: { pump: c.pump, min_pct: c.min_pct } } }); dockSetDirty("mb-sub-fan", true);
      renderMbFanPanel();
    });
    ed.querySelector("#inp-fan-min").addEventListener("change", (e) => {
      c.min_pct = Math.max(15, Math.min(60, Number(e.target.value) || 30));
      api().mb_fan_save({ channels: { [cid]: { min_pct: c.min_pct } } }); dockSetDirty("mb-sub-fan", true);
      renderMbFanPanel();
    });

    const mbody = ed.querySelector("#fan-mode-body");
    if (c.mode === "bios") {
      mbody.innerHTML = `<div class="title-hint" style="padding:14px 0">Quạt đang chạy theo đường cong Q-Fan mặc định của BIOS mainboard.</div>`;
    } else if (c.mode === "fixed") {
      mbody.innerHTML = `
        <div class="leica-slider-wrap" style="padding:12px 0">
          <span class="micro-label">TỐC ĐỘ CỐ ĐỊNH</span>
          <div class="leica-track">
            <input type="range" id="rng-fan-fixed" min="${floor}" max="100" value="${Math.max(floor, c.fixed || 50)}" />
            <div class="leica-ticks"></div>
          </div>
          <span class="slider-readout" id="val-fan-fixed">${Math.max(floor, c.fixed || 50)}%</span>
        </div>
      `;
      const rng = mbody.querySelector("#rng-fan-fixed");
      rng.addEventListener("input", () => {
        c.fixed = Number(rng.value);
        mbody.querySelector("#val-fan-fixed").textContent = `${c.fixed}%`;
      });
      rng.addEventListener("change", () => {
        api().mb_fan_save({ channels: { [cid]: { fixed: c.fixed } } }); dockSetDirty("mb-sub-fan", true);
      });
    } else {
      // Interactive Curve Editor
      const fanSources = getFanSources();
      const hystOpts = (c.source === "water" || Math.round(Number(c.hyst || 3)) === 1) ? [1, 2, 3, 5] : [2, 3, 5];
      mbody.innerHTML = `
        <div class="inline-actions" style="justify-content:space-between;margin-bottom:10px">
          <div class="inline-actions">
            <span class="muted-label">Theo nhiệt độ:</span>
            <div class="seg-trough seg-compact fan-src-trough" id="fan-src-seg">
              ${fanSources.map((s) => `<button type="button" data-src="${esc(s.key)}">${esc(s.label)}</button>`).join("")}
            </div>
          </div>
          <div class="inline-actions">
            <span class="muted-label">Trễ giảm:</span>
            <div class="seg-trough seg-compact" id="fan-hyst-seg">
              ${hystOpts.map((h) => `<button type="button" data-hyst="${h}">${h}°C</button>`).join("")}
            </div>
          </div>
        </div>
        <div class="curve-stage" id="mb-full-curve"></div>
      `;
      mbody.querySelectorAll("#fan-src-seg button").forEach((b) => {
        b.classList.toggle("active", b.dataset.src === c.source);
        b.addEventListener("click", async () => {
          const nextSrc = b.dataset.src;
          if (nextSrc === c.source) return;
          c.source = nextSrc;
          api().mb_fan_save({ channels: { [cid]: { source: c.source } } });
          dockSetDirty("mb-sub-fan", true);
          renderMbFanPanel();

          if (nextSrc === "water" && waterHasCfg() && !water.curveAsked.has(cid)) {
            water.curveAsked.add(cid);
            const ok = await askConfirm({
              eyebrow: "NƯỚC LÀM MÁT",
              title: "Nạp đường cong mặc định cho nước?",
              message: "Bạn vừa chọn nguồn nhiệt Nước làm mát (T_Sensor). Bạn có muốn nạp đường cong quạt mặc định tối ưu cho nhiệt độ nước (28–40 °C) không?",
              okText: "Nạp đường cong mặc định",
              cancelText: "Giữ đường cong hiện tại",
            });
            if (!ok) return;
            let def = WATER_DEFAULT_CURVE_FALLBACK;
            if (api() && typeof api().water_default_curve === "function") {
              try {
                const res = await api().water_default_curve();
                if (res && res.ok && Array.isArray(res.points) && res.points.length >= 2) {
                  def = res;
                }
              } catch (_) {}
            }
            const curCh = state.cfg && state.cfg.mb_fan && state.cfg.mb_fan.channels && state.cfg.mb_fan.channels[cid];
            if (!curCh) return;
            const chFloor = curCh.pump ? Number(curCh.min_pct || 30) : 0;
            curCh.points = def.points.map((p) => [Number(p[0]), Math.max(chFloor, Math.min(100, Math.round(Number(p[1]))))]);
            if (def.hyst != null && Number.isFinite(Number(def.hyst))) {
              curCh.hyst = Number(def.hyst);
            }
            state.cfg.mb_fan.preset = "";
            api().mb_fan_save({
              preset: "",
              channels: { [cid]: { source: "water", points: curCh.points, hyst: curCh.hyst } },
            });
            dockSetDirty("mb-sub-fan", true);
            renderMbFanPanel();
            toast("Đã nạp đường cong mặc định cho nước làm mát.");
          }
        });
      });
      mbody.querySelectorAll("#fan-hyst-seg button").forEach((b) => {
        b.classList.toggle("active", Math.round(Number(c.hyst || 3)) === Number(b.dataset.hyst));
        b.addEventListener("click", () => {
          c.hyst = Number(b.dataset.hyst);
          api().mb_fan_save({ channels: { [cid]: { hyst: c.hyst } } }); dockSetDirty("mb-sub-fan", true);
          renderMbFanPanel();
        });
      });

      const liveT = getLiveTempForSource(c.source);
      renderFanCurveSvg(mbody.querySelector("#mb-full-curve"), c, liveT, true, (pts) => {
        c.points = pts;
        fc.preset = "";
        api().mb_fan_save({ preset: "", channels: { [cid]: { points: pts } } }); dockSetDirty("mb-sub-fan", true);
      });
    }
  }

  function updateFanLiveNumbers() {
    const snaps = (state.tel && state.tel.fan_snap) || [];
    snaps.forEach((s) => {
      const rEl = document.getElementById(`fan-rpm-${s.id}`);
      if (rEl) rEl.innerHTML = `${Math.round(s.rpm)} <span style="font-size:11px;color:var(--text-muted)">RPM</span>`;
      const pEl = document.getElementById(`fan-pct-${s.id}`);
      if (pEl) pEl.textContent = `${Math.round(s.pwm)}%`;
    });
    const fc = state.cfg.mb_fan;
    const c = fc.channels[String(fc.sel || "0")];
    const fullBox = document.getElementById("mb-full-curve");
    if (c && c.mode === "curve" && fullBox) {
      renderFanCurveSvg(fullBox, c, getLiveTempForSource(c.source), true, (pts) => {
        c.points = pts;
        fc.preset = "";
        api().mb_fan_save({ preset: "", channels: { [String(fc.sel)]: { points: pts } } }); dockSetDirty("mb-sub-fan", true);
      });
    }
  }

  // Smooth Anti-Aliased SVG Fan Curve with Large Readable % Labels & 60fps Drag
  function renderFanCurveSvg(container, chCfg, liveTemp, interactive, onCommit) {
    if (!container) return;
    // v2.3.2: draw at the container's real pixel size (no stretched text)
    const W = Math.max(320, Math.round(container.clientWidth || 720));
    const H = Math.max(120, Math.round(container.clientHeight || (interactive ? 252 : 174)));
    container.__curve = { chCfg, liveTemp, interactive, onCommit, w: W, h: H };
    if (curveResizeObs && !container.__curveObserved) { curveResizeObs.observe(container); container.__curveObserved = true; }
    const padL = 44, padR = 24, padT = 34, padB = 30;
    const cw = W - padL - padR;
    const ch = H - padT - padB;
    const isWater = chCfg.source === "water";
    const tMin = 20, tMax = isWater ? 50 : 100;
    const tTicks = isWater ? [20, 25, 30, 35, 40, 45, 50] : [20, 40, 60, 80, 100];
    const floor = chCfg.pump ? Number(chCfg.min_pct || 30) : 0;
    const pts = (chCfg.points || [[35, 30], [50, 45], [70, 72], [85, 100]]).map((p) => [Number(p[0]), Number(p[1])]);

    const clampT = (t) => Math.max(tMin, Math.min(tMax, t));
    const xOf = (t) => padL + ((clampT(t) - tMin) / (tMax - tMin)) * cw;
    const yOf = (p) => padT + (1 - p / 100) * ch;
    const tOf = (x) => Math.round(tMin + ((x - padL) / cw) * (tMax - tMin));
    const pOf = (y) => Math.round((1 - (y - padT) / ch) * 100);

    const build = () => {
      // Build smooth path extending flat to left & right edges
      const ext = [[tMin, pts[0][1]], ...pts.map(([t, p]) => [clampT(t), p]), [tMax, pts[pts.length - 1][1]]];
      const coords = ext.map(([t, p]) => [xOf(t), yOf(p)]);
      const lineD = coords.map((pt, i) => `${i === 0 ? "M" : "L"} ${pt[0].toFixed(1)} ${pt[1].toFixed(1)}`).join(" ");
      const areaD = `${lineD} L ${xOf(tMax).toFixed(1)} ${(padT + ch).toFixed(1)} L ${xOf(tMin).toFixed(1)} ${(padT + ch).toFixed(1)} Z`;

      const gid = interactive ? "cg-full" : "cg-mini";
      let gridHtml = "";
      [0, 25, 50, 75, 100].forEach((p) => {
        const y = yOf(p);
        gridHtml += `<line x1="${padL}" y1="${y}" x2="${W - padR}" y2="${y}" stroke="var(--curve-grid)" stroke-width="1"/>`;
        if (interactive || p % 50 === 0) {
          gridHtml += `<text x="${padL - 8}" y="${y + 4}" text-anchor="end" fill="var(--text-muted)" font-size="11">${p}%</text>`;
        }
      });
      tTicks.forEach((t) => {
        const x = xOf(t);
        gridHtml += `<line x1="${x}" y1="${padT}" x2="${x}" y2="${padT + ch}" stroke="var(--curve-grid)" stroke-width="1"/>`;
        gridHtml += `<text x="${x}" y="${H - 9}" text-anchor="middle" fill="var(--text-muted)" font-size="11">${t}°C</text>`;
      });

      // Live temperature marker
      let liveHtml = "";
      if (liveTemp != null) {
        const ct = Math.max(tMin, Math.min(tMax, liveTemp));
        const cp = evalFanCurve(pts, ct, floor);
        const lx = xOf(ct), ly = yOf(cp);
        const pillHalf = isWater ? 55 : 50;
        const pillX = Math.max(padL + pillHalf + 2, Math.min(W - padR - pillHalf - 2, lx));
        const tail = Math.max(-(pillHalf - 12), Math.min(pillHalf - 12, lx - pillX));
        const tempTxt = isWater ? `${Number(liveTemp).toFixed(1)}°C` : `${Math.round(ct)}°C`;
        liveHtml = `
          <line x1="${lx.toFixed(1)}" y1="${padT - 4}" x2="${lx.toFixed(1)}" y2="${padT + ch}" stroke="var(--emerald)" stroke-width="1.4" stroke-dasharray="3 3" opacity="0.8"/>
          <circle cx="${lx.toFixed(1)}" cy="${ly.toFixed(1)}" r="5" fill="var(--emerald)" stroke="var(--bg-base)" stroke-width="2"/>
          <g class="live-chip" transform="translate(${pillX.toFixed(1)}, 15)">
            <rect x="${-pillHalf}" y="-11" width="${pillHalf * 2}" height="22" rx="11"/>
            <path class="lc-tail" d="M ${(tail - 4).toFixed(1)} 10.5 L ${tail.toFixed(1)} 15 L ${(tail + 4).toFixed(1)} 10.5 Z"/>
            <circle cx="${-(pillHalf - 12)}" cy="0" r="3" fill="var(--emerald)"/>
            <text class="lc-temp" x="${-(pillHalf - 20)}" y="4">${tempTxt}</text>
            <path class="lc-arrow" d="M 6 -3 L 9.5 0 L 6 3"/>
            <text class="lc-pct" x="${pillHalf - 8}" y="4.2" text-anchor="end">${cp}%</text>
          </g>
        `;
      }

      // Draggable handles with LARGE crisp % labels
      let nodesHtml = "";
      pts.forEach(([t, p], i) => {
        const cx = xOf(t), cy = yOf(p);
        const lblY = cy < padT + 22 ? cy + 24 : cy - 14;
        nodesHtml += `
          <g class="curve-node" data-idx="${i}">
            <text x="${cx.toFixed(1)}" y="${lblY.toFixed(1)}" text-anchor="middle" fill="var(--text-primary)" font-size="14" font-weight="700">${p}%</text>
            <circle cx="${cx.toFixed(1)}" cy="${cy.toFixed(1)}" r="${interactive ? 7.5 : 5.5}" fill="var(--bg-base)" stroke="var(--curve-stroke)" stroke-width="2.8" class="${interactive ? "curve-handle" : ""}" data-idx="${i}"/>
            ${interactive ? `<circle cx="${cx.toFixed(1)}" cy="${cy.toFixed(1)}" r="16" fill="transparent" class="curve-handle" data-idx="${i}"/>` : ""}
          </g>
        `;
      });

      return `
        <defs>
          <linearGradient id="${gid}" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stop-color="var(--curve-stroke)" stop-opacity="0.28"/>
            <stop offset="100%" stop-color="var(--curve-stroke)" stop-opacity="0.01"/>
          </linearGradient>
        </defs>
        ${gridHtml}
        <path d="${areaD}" fill="url(#${gid})"/>
        <path d="${lineD}" fill="none" stroke="var(--curve-stroke)" stroke-width="2.8" stroke-linecap="round" stroke-linejoin="round"/>
        ${liveHtml}
        ${nodesHtml}
      `;
    };

    container.innerHTML = `<svg class="curve-svg" viewBox="0 0 ${W} ${H}">${build()}</svg>`;

    if (!interactive) return;
    const svg = container.querySelector("svg");
    svg.querySelectorAll(".curve-handle").forEach((el) => {
      el.addEventListener("pointerdown", (ev) => {
        ev.preventDefault();
        const idx = Number(el.dataset.idx);
        state.activeDrag = true;
        svg.setPointerCapture(ev.pointerId);

        const move = (e) => {
          const rect = svg.getBoundingClientRect();
          const sx = ((e.clientX - rect.left) / rect.width) * W;
          const sy = ((e.clientY - rect.top) / rect.height) * H;
          const minT = idx === 0 ? tMin : pts[idx - 1][0] + 2;
          const maxT = idx === pts.length - 1 ? (isWater ? 50 : 98) : pts[idx + 1][0] - 2;
          const nt = Math.max(minT, Math.min(maxT, tOf(sx)));
          const np = Math.max(floor, Math.min(100, pOf(sy)));
          pts[idx] = [nt, np];
          chCfg.points = pts.map((x) => [...x]);
          svg.innerHTML = build(); // keep the <svg> so pointer capture survives the whole drag
        };
        const up = () => {
          state.activeDrag = false;
          svg.removeEventListener("pointermove", move);
          svg.removeEventListener("pointerup", up);
          svg.removeEventListener("pointercancel", up);
          renderFanCurveSvg(container, chCfg, liveTemp, true, onCommit);
          if (onCommit) onCommit(pts.map((x) => [...x]));
        };
        svg.addEventListener("pointermove", move);
        svg.addEventListener("pointerup", up);
        svg.addEventListener("pointercancel", up);
      });
    });
  }

  // Re-draw curves when their box changes size (window resize, UI scale)
  const curveResizeObs = typeof ResizeObserver !== "undefined" ? new ResizeObserver((entries) => {
    entries.forEach((en) => {
      const box = en.target, c = box.__curve;
      if (!c || state.activeDrag || !box.isConnected) return;
      if (Math.abs(box.clientWidth - c.w) < 2 && Math.abs(box.clientHeight - c.h) < 2) return;
      renderFanCurveSvg(box, c.chCfg, c.liveTemp, c.interactive, c.onCommit);
    });
  }) : null;

  // ------------------------- Board SVG Pins Overlay -------------------------
  // ------------- v2.3.2: zoom động cột trái tab Main (toạ độ ảnh main 637 x 707) -------------
  const BOARD_W = 637, BOARD_H = 707, STAGE_W = 282;
  const zoomState = { sub: null, sel: null, zoomed: false, target: null, first: true };

  function zoomPickSpot() {
    const sub = state.mbSub;
    let selKey = null, spot = null;
    if (sub === "led") {
      const m = state.cfg.mb_led;
      selKey = m.sync ? null : m.sel;
      const pt = selKey && (state.meta.mb_ports || []).find((p) => p.id === selKey);
      if (pt) spot = { pos: pt.pos, side: pt.side, dx: pt.dx || 0 };
    } else if (sub === "fan") {
      const fc = state.cfg.mb_fan;
      selKey = fc.sel != null ? String(fc.sel) : null;
      const c = selKey && fc.channels[selKey];
      const sp = c && (state.meta.fan_spots || []).find((x) => x.id === c.spot);
      if (sp) spot = { pos: sp.pos, side: sp.side, dx: sp.dx || 0 };
    }
    // Vào tab: luôn toàn cảnh. Đổi lựa chọn sau đó: lướt tới cổng/quạt vừa chọn.
    if (zoomState.sub !== sub) {
      zoomState.sub = sub; zoomState.sel = selKey; zoomState.zoomed = false;
    } else if (selKey !== zoomState.sel) {
      zoomState.sel = selKey; zoomState.zoomed = !!selKey;
    }
    return zoomState.zoomed ? spot : null;
  }

  function computeZoomTarget() {
    if (state.mbSub === "lcd") { zoomState.sub = "lcd"; return { fx: 93, fy: 205, s: 2.1 }; }
    if (state.mbSub === "ssd") { zoomState.sub = "ssd"; return { fx: BOARD_W / 2, fy: BOARD_H / 2, s: 1 }; }
    if (state.mbSub === "ram") { zoomState.sub = "ram"; return { fx: 548, fy: 165, s: 1.7 }; }
    const spot = zoomPickSpot();
    if (!spot) return { fx: BOARD_W / 2, fy: BOARD_H / 2, s: 1 };
    let [fx, fy] = spot.pos;
    if (spot.side === "right") fx -= 70;            // nhãn nằm bên trái đầu cắm
    else if (spot.side === "top") fy += 55;         // nhãn nằm dưới đầu cắm
    else if (spot.side === "bottom") fy -= 45;      // nhãn nằm trên đầu cắm
    fx += spot.dx * 0.5;
    return { fx, fy, s: 1.7 };
  }

  function applyZoom(t) {
    const clip = $("mb-zoom"), stage = $("mb-vitrine-stage");
    if (!clip || !stage || !t) return 1;
    zoomState.target = t;
    const W = clip.clientWidth, H = clip.clientHeight;
    if (!W || !H) return t.s;                        // view đang ẩn: áp lại khi hiện
    const base = Math.min(W / STAGE_W, H / (STAGE_W * BOARD_H / BOARD_W));
    const s = base * t.s, k = STAGE_W / BOARD_W;
    const bw = STAGE_W * s, bh = STAGE_W * BOARD_H / BOARD_W * s;
    let tx = W / 2 - t.fx * k * s, ty = H / 2 - t.fy * k * s;
    // cho lố mép main một chút để đầu cắm sát mép không nằm trong vùng mờ
    const mx = t.s > 1 ? W * 0.14 : 0, my = t.s > 1 ? H * 0.14 : 0;
    tx = bw <= W ? (W - bw) / 2 : Math.min(mx, Math.max(W - bw - mx, tx));
    ty = bh <= H ? (H - bh) / 2 : Math.min(my, Math.max(H - bh - my, ty));
    if (zoomState.first) { clip.classList.add("no-anim"); }
    stage.style.transform = `translate(${tx.toFixed(1)}px, ${ty.toFixed(1)}px) scale(${s.toFixed(4)})`;
    if (zoomState.first) { zoomState.first = false; requestAnimationFrame(() => requestAnimationFrame(() => clip.classList.remove("no-anim"))); }
    const rb = $("btn-mb-zoom-reset");
    if (rb) rb.classList.toggle("hidden", !(state.mbSub !== "lcd" && t.s > 1));
    return t.s;
  }

  if (typeof ResizeObserver !== "undefined") {
    const zr = new ResizeObserver(() => { if (zoomState.target) applyZoom(zoomState.target); });
    const zc = document.getElementById("mb-zoom");
    if (zc) zr.observe(zc);
  }
  const zoomResetBtn = document.getElementById("btn-mb-zoom-reset");
  if (zoomResetBtn) zoomResetBtn.addEventListener("click", (e) => {
    e.stopPropagation();
    zoomState.zoomed = false;
    renderBoardPins();
  });

  function renderBoardPins() {
    const svg = $("mb-pin-svg");
    if (!svg) return;
    svg.innerHTML = "";
    if (state.view !== "mb") return;
    const zs = applyZoom(computeZoomTarget());
    // Nhãn cổng không phình theo zoom (chỉ to lên ~1.45x khi đang zoom)
    const lk = Math.min(1, 1.45 / zs);
    const wrapK = (bx, by, inner) => lk >= 0.999 ? inner
      : `<g transform="translate(${bx} ${by}) scale(${lk.toFixed(3)}) translate(${-bx} ${-by})">${inner}</g>`;
    if (state.mbSub === "lcd" || state.mbSub === "ssd" || state.mbSub === "ram") return;

    if (state.mbSub === "led") {
      const m = state.cfg.mb_led;
      const seenPos = new Map();
      (state.meta.mb_ports || []).forEach((pt) => {
        const p = m.ports[pt.id];
        const [bx, by] = pt.pos;
        const posKey = `${bx},${by}`;
        const dup = seenPos.get(posKey) || 0;
        seenPos.set(posKey, dup + 1);
        const yOff = dup * 32;
        const sel = !m.sync && m.sel === pt.id;
        const effMode = m.sync ? m.all.mode : p.mode;
        const sample = (state.tel && state.tel.mb_temp_sample) || null;
        let col = p.off ? "#666C7E" : (m.sync ? m.all.color : p.color);
        if (!p.off && effMode === PRISM_MODE) col = "#A855F7";
        else if (!p.off && effMode === TEMP_MODE) col = (sample && sample.alarm) ? "#FF0000" : ((sample && sample.color) || (m.temp && m.temp.colors && m.temp.colors[1]) || col);
        const label = (p.label || pt.id.toUpperCase()).slice(0, 12);
        const tx = pt.side === "right" ? bx - 118 : bx + (pt.dx || 0) - 55;
        const ty = pt.side === "right" ? by - 14 + yOff : by - 58;

        const g = document.createElementNS("http://www.w3.org/2000/svg", "g");
        g.setAttribute("class", "pin-hit");
        g.innerHTML = wrapK(bx, by, `
          <line x1="${bx}" y1="${by}" x2="${tx + 55}" y2="${ty + 15}" stroke="${sel ? "var(--accent-hi)" : "rgba(255,255,255,0.45)"}" stroke-width="2" stroke-dasharray="4 3"/>
          <circle cx="${bx}" cy="${by}" r="${sel ? 14 : 10}" fill="${col}" fill-opacity="0.32"/>
          <circle cx="${bx}" cy="${by}" r="${sel ? 8 : 6}" fill="${col}" stroke="#FFFFFF" stroke-width="2"/>
          <rect x="${tx}" y="${ty}" width="112" height="28" rx="14" class="pin-label-bg ${sel ? "active" : ""}"/>
          <text x="${tx + 56}" y="${ty + 19}" text-anchor="middle" class="pin-label-txt">${esc(label)}</text>
        `);
        g.addEventListener("click", () => {
          m.sel = pt.id;
          m.sync = false;
          api().mb_led_save({ sel: pt.id, sync: false });
          renderMbLedPanel();
          renderBoardPins();
        });
        svg.appendChild(g);
      });
    } else if (state.mbSub === "fan") {
      const fc = state.cfg.mb_fan;
      const snaps = (state.tel && state.tel.fan_snap) || [];
      const snapMap = new Map(snaps.map((s) => [s.id, s]));
      const drawnSpots = new Set();

      Object.keys(fc.channels).forEach((cid) => {
        const c = fc.channels[cid];
        const s = snapMap.get(cid);
        if (fc.hide_zero && snaps.length && s && s.rpm <= 0 && cid !== String(fc.sel)) return;
        const spot = (state.meta.fan_spots || []).find((x) => x.id === c.spot);
        if (!spot) return;
        const sel = String(fc.sel) === cid;
        const posKey = `${spot.pos[0]},${spot.pos[1]}`;
        if (drawnSpots.has(posKey) && !sel) return;
        drawnSpots.add(posKey);

        const [bx, by] = spot.pos;
        const pw = 128;
        const tx = spot.side === "right"
          ? Math.max(18, bx - pw - 20)
          : Math.max(18, Math.min(637 - pw - 18, bx + (spot.dx || 0) - pw / 2));
        const ty = spot.side === "top" ? by + 24 : spot.side === "bottom" ? by - 54 : by - 14;
        const txt = s ? `${Math.round(s.rpm)} RPM` : (c.label || spot.title).slice(0, 13);

        const g = document.createElementNS("http://www.w3.org/2000/svg", "g");
        g.setAttribute("class", "pin-hit");
        g.innerHTML = wrapK(bx, by, `
          <line x1="${bx}" y1="${by}" x2="${tx + pw / 2}" y2="${ty + 14}" stroke="${sel ? "var(--accent-hi)" : "rgba(255,255,255,0.45)"}" stroke-width="2" stroke-dasharray="4 3"/>
          <circle cx="${bx}" cy="${by}" r="${sel ? 13 : 9}" fill="var(--accent-hi)" fill-opacity="${sel ? 0.35 : 0.16}"/>
          <circle cx="${bx}" cy="${by}" r="${sel ? 7.5 : 5.5}" fill="${sel ? "var(--accent-hi)" : "var(--emerald)"}" stroke="#FFFFFF" stroke-width="2"/>
          <rect x="${tx}" y="${ty}" width="${pw}" height="28" rx="14" class="pin-label-bg ${sel ? "active" : ""}"/>
          <text x="${tx + pw / 2}" y="${ty + 19}" text-anchor="middle" class="pin-label-txt" style="font-size:16px">${esc(txt)}</text>
        `);
        g.addEventListener("click", () => {
          fc.sel = cid;
          api().mb_fan_save({ sel: cid });
          renderMbFanPanel();
          renderBoardPins();
        });
        svg.appendChild(g);
      });
    }
  }

  // =========================================================================
  //  TURZX 5.2" SCREEN & WYSIWYG DRAG-DROP BUILDER (GPU DEVICE VIEW)
  // =========================================================================
  const TURZX_DEFAULT_FONTS = ["Segoe UI", "Cascadia Mono", "Consolas", "Arial", "Impact"];
  const TURZX_SNAP_GRID = 8;
  const TURZX_ALIGN_TOL = 6;
  const TURZX_MIN_SIZE = 24;
  const TURZX_UNDO_LIMIT = 50;

  const turzx = {
    info: null,             // { ok, connected, native, fps_max, video, video_convert, error }
    types: [],              // [{ type, label, default_size, props }]
    fonts: [],              // string[]
    sources: [],            // [{ key, label, unit, group, value }]
    templates: null,        // [{ id, name, orient, png }]
    editId: null,           // layout id dang chinh
    selectedId: null,       // widget id dang chon
    inspTab: "widget",      // 'widget' | 'layout'
    renamingId: null,       // layout id dang doi ten
    thumbs: {},             // { [layoutId]: dataUrl }
    undoStack: [],          // [{ layoutId, layout, selectedId }]
    redoStack: [],
    pendingPatch: null,
    pendingPreview: false,
    saveTimer: null,
    saveSeq: 0,
    previewTimer: null,
    previewInFlight: false,
    previewSeq: 0,
    dragging: false,
    scale: 0.5,
    openSourceKey: null,
    sourceQuery: "",
    stageObserverBound: false,
  };

  function turzxClone(v) {
    return JSON.parse(JSON.stringify(v));
  }

  function turzxHasCfg() {
    return !!(state.cfg && state.cfg.turzx && typeof state.cfg.turzx === "object");
  }

  function turzxApiFn(name) {
    return api() && typeof api()[name] === "function" ? api()[name] : null;
  }

  function turzxCanvasDims(layout) {
    return layout && layout.orient === "portrait"
      ? { cw: 720, ch: 1280 }
      : { cw: 1280, ch: 720 };
  }

  function turzxSnap8(v) {
    return Math.round(v / TURZX_SNAP_GRID) * TURZX_SNAP_GRID;
  }

  function turzxNormText(s) {
    return String(s || "")
      .normalize("NFD")
      .replace(/[\u0300-\u036f]/g, "")
      .replace(/đ/g, "d")
      .replace(/Đ/g, "D")
      .toLowerCase();
  }

  function turzxBaseName(p) {
    const s = String(p || "").trim();
    if (!s) return "";
    const parts = s.split(/[\\/]/);
    return parts[parts.length - 1] || s;
  }

  function turzxEnsureLayoutShape(l, fallbackName) {
    if (!l || typeof l !== "object") return null;
    if (!l.name) l.name = fallbackName || "Bố cục";
    if (l.orient !== "portrait" && l.orient !== "landscape") l.orient = "landscape";
    if (!l.background || typeof l.background !== "object") {
      l.background = { type: "color", value: "#05070c", fit: "cover" };
    }
    if (!l.background.type) l.background.type = "color";
    if (l.background.value == null) l.background.value = "#05070c";
    if (!l.background.fit) l.background.fit = "cover";
    if (!Array.isArray(l.widgets)) l.widgets = [];
    return l;
  }

  function turzxEnsureEditId() {
    if (!turzxHasCfg()) { turzx.editId = null; return null; }
    const tz = state.cfg.turzx;
    if (!tz.layouts || typeof tz.layouts !== "object") tz.layouts = {};
    const ids = Object.keys(tz.layouts);
    if (!ids.length) {
      turzx.editId = null;
      return null;
    }
    if (!turzx.editId || !tz.layouts[turzx.editId]) {
      turzx.editId = tz.active && tz.layouts[tz.active] ? tz.active : ids[0];
    }
    turzxEnsureLayoutShape(tz.layouts[turzx.editId], turzx.editId);
    return turzx.editId;
  }

  function turzxCurrentLayout() {
    const id = turzxEnsureEditId();
    if (!id) return null;
    return state.cfg.turzx.layouts[id] || null;
  }

  function turzxClampWidget(w, cw, ch) {
    w.w = Math.max(TURZX_MIN_SIZE, Math.min(cw, Math.round(Number(w.w) || 120)));
    w.h = Math.max(TURZX_MIN_SIZE, Math.min(ch, Math.round(Number(w.h) || 60)));
    w.x = Math.max(0, Math.min(cw - w.w, Math.round(Number(w.x) || 0)));
    w.y = Math.max(0, Math.min(ch - w.h, Math.round(Number(w.y) || 0)));
    return w;
  }

  function turzxTypeDef(typeName) {
    return turzx.types.find((t) => t.type === typeName) || null;
  }

  const turzxHomeThumb = { activeId: null, loading: false };

  function turzxSetHomeThumbImg(png) {
    const img = $("home-turzx-thumb-img");
    const ph = $("home-turzx-thumb-ph");
    if (!img || !ph) return;
    if (png) {
      img.src = png;
      img.classList.remove("hidden");
      ph.classList.add("hidden");
    } else {
      img.removeAttribute("src");
      img.classList.add("hidden");
      ph.classList.remove("hidden");
    }
  }

  async function turzxSyncHomeThumb(force = false) {
    const ph = $("home-turzx-thumb-ph");
    if (!turzxHasCfg()) {
      turzxHomeThumb.activeId = null;
      if (ph) ph.textContent = "Chưa hỗ trợ";
      turzxSetHomeThumbImg(null);
      return;
    }
    const tz = state.cfg.turzx;
    const activeId = tz.active && tz.layouts && tz.layouts[tz.active]
      ? tz.active
      : Object.keys(tz.layouts || {})[0] || null;
    if (!activeId) {
      turzxHomeThumb.activeId = null;
      if (ph) ph.textContent = "Chưa có bố cục";
      turzxSetHomeThumbImg(null);
      return;
    }
    if (!force && turzxHomeThumb.activeId === activeId) return;
    if (!force && turzx.thumbs[activeId]) {
      turzxHomeThumb.activeId = activeId;
      turzxSetHomeThumbImg(turzx.thumbs[activeId]);
      return;
    }
    const fn = turzxApiFn("turzx_preview");
    if (!fn) {
      if (ph) ph.textContent = "Chưa có ảnh xem trước";
      turzxSetHomeThumbImg(null);
      return;
    }
    if (turzxHomeThumb.loading && !force) return;
    turzxHomeThumb.loading = true;
    turzxHomeThumb.activeId = activeId;
    try {
      const res = await fn(activeId);
      if (res && res.ok && res.png) {
        turzx.thumbs[activeId] = res.png;
        if (turzxHomeThumb.activeId === activeId) {
          turzxSetHomeThumbImg(res.png);
        }
      } else if (turzxHomeThumb.activeId === activeId) {
        if (ph) ph.textContent = "Chưa có ảnh xem trước";
        turzxSetHomeThumbImg(null);
      }
    } catch (_) {
      if (turzxHomeThumb.activeId === activeId) {
        if (ph) ph.textContent = "Chưa có ảnh xem trước";
        turzxSetHomeThumbImg(null);
      }
    } finally {
      turzxHomeThumb.loading = false;
    }
  }

  function turzxSyncHomeStatus(telTurzx) {
    const dot = $("st-dot-turzx"), txt = $("st-txt-turzx");
    const dev = $("home-turzx-device");
    const elLay = $("htz-layout"), elBr = $("htz-bright"), elOr = $("htz-orient");

    if (!turzxHasCfg()) {
      if (dot) dot.className = "dot dot-muted";
      if (txt) { txt.textContent = "Chưa hỗ trợ"; txt.classList.add("offline"); }
      if (dev) { dev.classList.add("is-dim"); dev.classList.remove("is-portrait"); }
      if (elLay) { elLay.textContent = "--"; elLay.removeAttribute("title"); }
      if (elBr) elBr.textContent = "--";
      if (elOr) elOr.textContent = "--";
      turzxSyncHomeThumb();
      return;
    }

    const tz = state.cfg.turzx;
    const info = turzx.info;
    const ok = telTurzx ? !!telTurzx.ok : !!(info && info.connected);
    const isOff = tz.enabled === false;
    const activeId = tz.active && tz.layouts && tz.layouts[tz.active]
      ? tz.active
      : Object.keys(tz.layouts || {})[0] || null;
    const activeLay = activeId ? tz.layouts[activeId] : null;
    const activeName = activeLay && activeLay.name ? String(activeLay.name) : "--";

    if (dot) dot.className = "dot " + (ok && !isOff ? "dot-emerald" : "dot-muted");
    if (txt) {
      txt.textContent = !ok
        ? (telTurzx || info ? "Chưa kết nối" : "Chờ kết nối")
        : (isOff ? "Đang tắt" : "Hoạt động");
      txt.classList.toggle("offline", !ok || isOff);
    }
    if (dev) dev.classList.toggle("is-dim", !ok || isOff);

    if (elLay) {
      elLay.textContent = activeName;
      if (activeName !== "--") elLay.title = activeName;
      else elLay.removeAttribute("title");
    }
    if (elBr) {
      const br = Number(tz.brightness);
      elBr.textContent = tz.brightness != null && isFinite(br) ? `${Math.round(br)}%` : "--";
    }
    const img = $("home-turzx-thumb-img");
    const hasImgDims = !!(img && !img.classList.contains("hidden") && img.complete && img.naturalWidth > 0 && img.naturalHeight > 0);
    let portrait = null;
    if (hasImgDims) {
      portrait = img.naturalHeight > img.naturalWidth;
    } else if (activeLay && activeLay.orient) {
      portrait = activeLay.orient === "portrait";
    } else if (activeLay) {
      portrait = tz.rotation === 90 || tz.rotation === 270;
    }
    if (dev && portrait !== null) dev.classList.toggle("is-portrait", portrait);
    if (elOr) elOr.textContent = portrait === null ? "--" : (portrait ? "Dọc" : "Ngang");

    turzxSyncHomeThumb();
  }

  function turzxUpdateHistButtons() {
    const u = $("btn-turzx-undo"), r = $("btn-turzx-redo");
    if (u) u.disabled = turzx.undoStack.length === 0;
    if (r) r.disabled = turzx.redoStack.length === 0;
  }

  function turzxPushUndo(layoutId, layoutSnapshot, selectedId) {
    if (!layoutId || !layoutSnapshot) return;
    turzx.undoStack.push({
      layoutId,
      layout: turzxClone(layoutSnapshot),
      selectedId: selectedId || null,
    });
    if (turzx.undoStack.length > TURZX_UNDO_LIMIT) turzx.undoStack.shift();
    turzx.redoStack = [];
    turzxUpdateHistButtons();
  }

  function turzxUndo() {
    if (!turzxHasCfg() || !turzx.undoStack.length) return false;
    const entry = turzx.undoStack.pop();
    const cur = state.cfg.turzx.layouts && state.cfg.turzx.layouts[entry.layoutId];
    if (cur) {
      turzx.redoStack.push({
        layoutId: entry.layoutId,
        layout: turzxClone(cur),
        selectedId: turzx.selectedId,
      });
    }
    state.cfg.turzx.layouts[entry.layoutId] = turzxClone(entry.layout);
    turzx.editId = entry.layoutId;
    turzx.selectedId = entry.selectedId;
    turzx.inspTab = turzx.selectedId ? "widget" : "layout";
    turzxUpdateHistButtons();
    turzxRenderAll();
    turzxQueueSave({ layouts: { [entry.layoutId]: state.cfg.turzx.layouts[entry.layoutId] } }, { previewAfter: true, immediate: true });
    return true;
  }

  function turzxRedo() {
    if (!turzxHasCfg() || !turzx.redoStack.length) return false;
    const entry = turzx.redoStack.pop();
    const cur = state.cfg.turzx.layouts && state.cfg.turzx.layouts[entry.layoutId];
    if (cur) {
      turzx.undoStack.push({
        layoutId: entry.layoutId,
        layout: turzxClone(cur),
        selectedId: turzx.selectedId,
      });
    }
    state.cfg.turzx.layouts[entry.layoutId] = turzxClone(entry.layout);
    turzx.editId = entry.layoutId;
    turzx.selectedId = entry.selectedId;
    turzx.inspTab = turzx.selectedId ? "widget" : "layout";
    turzxUpdateHistButtons();
    turzxRenderAll();
    turzxQueueSave({ layouts: { [entry.layoutId]: state.cfg.turzx.layouts[entry.layoutId] } }, { previewAfter: true, immediate: true });
    return true;
  }

  function turzxMergePatch(target, patch) {
    const out = target ? turzxClone(target) : {};
    Object.keys(patch || {}).forEach((k) => {
      if (k === "layouts" && patch.layouts && typeof patch.layouts === "object") {
        out.layouts = Object.assign({}, out.layouts || {});
        Object.keys(patch.layouts).forEach((lid) => {
          out.layouts[lid] = turzxClone(patch.layouts[lid]);
        });
      } else {
        out[k] = turzxClone(patch[k]);
      }
    });
    return out;
  }

  function turzxQueueSave(patch, opts = {}) {
    if (!turzxHasCfg()) return;
    dockSetDirty("turzx-sub-main", true);
    turzx.pendingPatch = turzxMergePatch(turzx.pendingPatch, patch);
    if (opts.previewAfter !== false) turzx.pendingPreview = true;
    if (turzx.saveTimer) {
      clearTimeout(turzx.saveTimer);
      turzx.saveTimer = null;
    }
    if (opts.immediate) {
      turzxFlushSave();
    } else {
      turzx.saveTimer = setTimeout(() => {
        turzx.saveTimer = null;
        turzxFlushSave();
      }, 150);
    }
  }

  async function turzxFlushSave() {
    if (turzx.saveTimer) {
      clearTimeout(turzx.saveTimer);
      turzx.saveTimer = null;
    }
    const patch = turzx.pendingPatch;
    const needPreview = turzx.pendingPreview;
    turzx.pendingPatch = null;
    turzx.pendingPreview = false;
    if (!patch) return { ok: true };

    const fn = turzxApiFn("turzx_save");
    if (!fn) return { ok: false };
    const seq = ++turzx.saveSeq;
    try {
      const res = await fn(patch);
      if (seq === turzx.saveSeq && !turzx.pendingPatch && !turzx.dragging && res && res.ok && res.turzx) {
        state.cfg.turzx = res.turzx;
        turzxEnsureEditId();
      }
      if (needPreview && state.view === "turzx") {
        turzxFetchPreview(true);
      }
      return res || { ok: true };
    } catch (e) {
      console.error("turzx_save error:", e);
      return { ok: false, error: (e && e.message) || "Lỗi lưu nháp TURZX." };
    }
  }

  async function turzxFetchPreview(force = false, targetId = null) {
    if (!turzxHasCfg()) return;
    const fn = turzxApiFn("turzx_preview");
    if (!fn) return;
    const id = targetId || turzxEnsureEditId();
    if (!id) return;
    if (!force && (turzx.previewInFlight || turzx.dragging)) return;

    const isCurrent = id === turzx.editId;
    if (isCurrent) turzx.previewInFlight = true;
    const seq = isCurrent ? ++turzx.previewSeq : 0;
    try {
      const res = await fn(id);
      if (res && res.ok && res.png) {
        turzx.thumbs[id] = res.png;
        const thumbImg = document.querySelector(`.turzx-lib-card[data-lid="${id.replace(/"/g, '\\"')}"] .turzx-lib-thumb img`);
        if (thumbImg) {
          thumbImg.src = res.png;
        } else {
          const thumbBox = document.querySelector(`.turzx-lib-card[data-lid="${id.replace(/"/g, '\\"')}"] .turzx-lib-thumb`);
          if (thumbBox) thumbBox.innerHTML = `<img src="${res.png}" alt="" draggable="false" />`;
        }
        if (isCurrent && seq === turzx.previewSeq && id === turzx.editId) {
          const img = $("turzx-preview-img");
          if (img) img.src = res.png;
        }
      }
    } catch (_) {
    } finally {
      if (isCurrent) turzx.previewInFlight = false;
    }
  }

  function turzxStartAutoPreview() {
    turzxStopAutoPreview();
    if (!turzxHasCfg()) return;
    turzx.previewTimer = setInterval(() => {
      if (state.view !== "turzx") {
        turzxStopAutoPreview();
        return;
      }
      if (state.hidden || document.hidden || turzx.dragging || turzx.previewInFlight || turzx.pendingPatch) return;
      turzxFetchPreview(false);
    }, 1500);
  }

  function turzxStopAutoPreview() {
    if (turzx.previewTimer) {
      clearInterval(turzx.previewTimer);
      turzx.previewTimer = null;
    }
  }

  async function turzxPrefetchThumbs() {
    if (!turzxHasCfg()) return;
    const ids = Object.keys(state.cfg.turzx.layouts || {});
    for (const id of ids) {
      if (state.view !== "turzx") return;
      if (turzx.thumbs[id]) continue;
      await turzxFetchPreview(true, id);
    }
  }

  async function turzxLoadInfo() {
    const fn = turzxApiFn("turzx_info");
    if (!fn) return;
    try {
      const res = await fn();
      turzx.info = Object.assign(
        { ok: false, connected: false, native: [720, 1280], fps_max: 10, video: false, video_convert: false, error: "" },
        res || {}
      );
    } catch (e) {
      turzx.info = { ok: false, connected: false, native: [720, 1280], fps_max: 10, video: false, video_convert: false, error: (e && e.message) || "Lỗi đọc trạng thái." };
    }
    turzxRenderTopbar();
    turzxSyncHomeStatus(state.tel && state.tel.status && state.tel.status.turzx);
    if (turzx.inspTab === "layout" && state.view === "turzx") turzxRenderInspector();
  }

  async function turzxLoadTypes() {
    if (state.meta && Array.isArray(state.meta.turzx_widget_types) && state.meta.turzx_widget_types.length) {
      turzx.types = state.meta.turzx_widget_types;
    }
    if (state.meta && Array.isArray(state.meta.turzx_fonts) && state.meta.turzx_fonts.length) {
      turzx.fonts = state.meta.turzx_fonts;
    }
    const fn = turzxApiFn("turzx_widget_types");
    if (fn) {
      try {
        const res = await fn();
        if (Array.isArray(res) && res.length) turzx.types = res;
      } catch (_) {}
    }
    turzxRenderAddToolbar();
    if (state.view === "turzx") turzxRenderInspector();
  }

  async function turzxLoadSources() {
    const fn = turzxApiFn("turzx_sources");
    if (!fn) return;
    try {
      const res = await fn();
      if (Array.isArray(res)) turzx.sources = res;
    } catch (_) {}
  }

  async function turzxEnter() {
    const unsup = $("turzx-unsupported");
    const shell = $("turzx-builder-shell");
    if (!turzxHasCfg()) {
      if (unsup) unsup.classList.remove("hidden");
      if (shell) shell.classList.add("hidden");
      turzxStopAutoPreview();
      turzxSyncHomeStatus(null);
      refreshDocks();
      return;
    }
    if (unsup) unsup.classList.add("hidden");
    if (shell) shell.classList.remove("hidden");

    turzxEnsureEditId();
    turzxBindStageObserver();
    turzxRenderAll();
    refreshDocks();

    await Promise.all([turzxLoadInfo(), turzxLoadTypes(), turzxLoadSources()]);
    if (state.view !== "turzx") return;
    turzxRenderAll();
    turzxFetchPreview(true);
    turzxPrefetchThumbs();
    turzxStartAutoPreview();
  }

  function turzxLeave() {
    turzxStopAutoPreview();
    turzx.openSourceKey = null;
    if (turzx.pendingPatch) turzxFlushSave();
  }

  function turzxBindStageObserver() {
    if (turzx.stageObserverBound) return;
    turzx.stageObserverBound = true;
    const wrap = $("turzx-stage-wrap");
    if (wrap && typeof ResizeObserver !== "undefined") {
      new ResizeObserver(() => {
        if (state.view === "turzx") turzxFitCanvas();
      }).observe(wrap);
    }
  }

  // ------------------------- Renderers -------------------------
  function turzxRenderAll() {
    if (!turzxHasCfg()) return;
    turzxRenderTopbar();
    turzxRenderLibrary();
    turzxRenderAddToolbar();
    turzxFitCanvas();
    turzxRenderOverlay();
    turzxRenderInspector();
    turzxUpdateHistButtons();
    turzxSyncHomeStatus(state.tel && state.tel.status && state.tel.status.turzx);
  }

  function turzxRenderTopbar() {
    if (!turzxHasCfg()) return;
    const tz = state.cfg.turzx;
    const info = turzx.info;

    // Connection pill
    const dot = $("turzx-conn-dot"), txt = $("turzx-conn-txt"), pill = $("turzx-conn-pill");
    if (dot && txt) {
      if (!info) {
        dot.className = "dot dot-muted";
        txt.textContent = "Đang kiểm tra...";
      } else if (info.connected) {
        dot.className = "dot dot-emerald";
        txt.textContent = "Đã kết nối";
        if (pill) pill.title = `TURZX 5.2" (${(info.native || [720, 1280]).join("×")})${info.video ? " · Hỗ trợ video nền" : ""}`;
      } else {
        dot.className = "dot dot-champagne";
        txt.textContent = "Chưa kết nối";
        if (pill) pill.title = info.error || "Không tìm thấy màn hình TURZX 5.2\"";
      }
    }

    // Enabled switch
    const enabled = tz.enabled !== false;
    setSwitch($("sw-turzx-enabled"), enabled);
    const enTxt = $("turzx-enabled-txt");
    if (enTxt) enTxt.textContent = enabled ? "BẬT" : "TẮT";

    // Brightness
    const br = Math.max(0, Math.min(100, Math.round(Number(tz.brightness ?? 80))));
    const brRng = $("rng-turzx-bright");
    if (brRng && document.activeElement !== brRng) brRng.value = String(br);
    const brVal = $("val-turzx-bright");
    if (brVal) brVal.textContent = `${br}%`;

    // Rotate 0/90/180/270
    const rot = [0, 90, 180, 270].includes(Number(tz.rotate)) ? Number(tz.rotate) : 0;
    document.querySelectorAll("#turzx-rot-seg button").forEach((b) => {
      b.classList.toggle("active", Number(b.dataset.rot) === rot);
    });

    // FPS 1..10 (or info.fps_max)
    const fpsMax = Math.max(1, Math.min(10, Number((info && info.fps_max) || 10)));
    const fps = Math.max(1, Math.min(fpsMax, Math.round(Number(tz.fps ?? 2))));
    const fpsSel = $("sel-turzx-fps");
    if (fpsSel) {
      if (fpsSel.options.length !== fpsMax) {
        fpsSel.innerHTML = "";
        for (let i = 1; i <= fpsMax; i++) {
          const o = document.createElement("option");
          o.value = String(i);
          o.textContent = `${i} FPS`;
          fpsSel.appendChild(o);
        }
      }
      fpsSel.value = String(fps);
    }

    // Active layout select
    const actSel = $("sel-turzx-active");
    if (actSel) {
      const layouts = tz.layouts || {};
      const ids = Object.keys(layouts);
      actSel.innerHTML = "";
      if (!ids.length) {
        const o = document.createElement("option");
        o.value = "";
        o.textContent = "(Chưa có mẫu)";
        actSel.appendChild(o);
      } else {
        ids.forEach((id) => {
          const o = document.createElement("option");
          o.value = id;
          o.textContent = (layouts[id] && layouts[id].name) || id;
          if (id === tz.active) o.selected = true;
          actSel.appendChild(o);
        });
      }
    }
  }

  function turzxRenderLibrary() {
    const strip = $("turzx-lib-strip");
    if (!strip || !turzxHasCfg()) return;
    const tz = state.cfg.turzx;
    const layouts = tz.layouts || {};
    const ids = Object.keys(layouts);
    strip.innerHTML = "";

    if (!ids.length) {
      strip.innerHTML = `<span class="title-hint" style="padding:6px 2px">Chưa có bố cục nào. Bấm "+ Từ mẫu có sẵn" hoặc "+ Trống" để bắt đầu.</span>`;
      return;
    }

    ids.forEach((id) => {
      const l = turzxEnsureLayoutShape(layouts[id], id);
      const isEditing = id === turzx.editId;
      const isActive = id === tz.active;
      const isPortrait = l.orient === "portrait";
      const thumb = turzx.thumbs[id];

      const card = document.createElement("div");
      card.className = "turzx-lib-card" + (isEditing ? " editing" : "");
      card.dataset.lid = id;
      card.innerHTML = `
        <div class="turzx-lib-thumb${isPortrait ? " portrait" : ""}">
          ${thumb ? `<img src="${thumb}" alt="" draggable="false" />` : `<span class="turzx-lib-thumb-ph">${isPortrait ? "9:16" : "16:9"}</span>`}
        </div>
        <div class="turzx-lib-meta">
          ${turzx.renamingId === id
            ? `<input class="glass-input turzx-lib-rename-inp" type="text" value="${esc(l.name)}" />`
            : `<div class="turzx-lib-name" title="${esc(l.name)}">${esc(l.name)}</div>`}
          <div class="turzx-lib-sub">
            <span>${isPortrait ? "Dọc" : "Ngang"}</span>
            ${isActive ? `<span class="turzx-run-pill">Đang chạy</span>` : ""}
          </div>
        </div>
        <div class="turzx-lib-btns">
          <button class="turzx-card-btn btn-tz-ren" type="button" title="Đổi tên" aria-label="Đổi tên">
            <svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M11.5 2.5l2 2L5 13H3v-2l8.5-8.5z"/></svg>
          </button>
          <button class="turzx-card-btn btn-tz-dup" type="button" title="Nhân bản" aria-label="Nhân bản">
            <svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="5.5" y="5.5" width="8" height="8" rx="1.5"/><path d="M10.5 5.5V3.5A1.5 1.5 0 0 0 9 2H3.5A1.5 1.5 0 0 0 2 3.5V9a1.5 1.5 0 0 0 1.5 1.5h2"/></svg>
          </button>
          <button class="turzx-card-btn danger btn-tz-del" type="button" title="Xoá bố cục" aria-label="Xoá bố cục" ${ids.length <= 1 ? "disabled" : ""}>
            <svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><path d="M4 4l8 8M12 4l-8 8"/></svg>
          </button>
        </div>
      `;

      card.addEventListener("click", (e) => {
        if (e.target.closest("button, input")) return;
        if (turzx.editId === id) return;
        turzx.editId = id;
        turzx.selectedId = null;
        turzx.openSourceKey = null;
        turzx.inspTab = "layout";
        turzxRenderAll();
        turzxFetchPreview(true);
      });

      const renInp = card.querySelector(".turzx-lib-rename-inp");
      if (renInp) {
        setTimeout(() => { renInp.focus(); renInp.select(); }, 0);
        const commitRename = () => {
          const nextName = renInp.value.trim();
          turzx.renamingId = null;
          const liveLay = turzxHasCfg() && state.cfg.turzx.layouts && state.cfg.turzx.layouts[id];
          if (liveLay && nextName && nextName !== liveLay.name) {
            turzxPushUndo(id, liveLay, turzx.selectedId);
            liveLay.name = nextName;
            turzxQueueSave({ layouts: { [id]: liveLay } }, { previewAfter: false });
          }
          turzxRenderTopbar();
          turzxRenderLibrary();
          if (turzx.editId === id && turzx.inspTab === "layout") turzxRenderInspector();
        };
        renInp.addEventListener("keydown", (ev) => {
          if (ev.key === "Enter") { ev.preventDefault(); commitRename(); }
          else if (ev.key === "Escape") { ev.preventDefault(); turzx.renamingId = null; turzxRenderLibrary(); }
        });
        renInp.addEventListener("blur", commitRename);
      }

      card.querySelector(".btn-tz-ren").addEventListener("click", (e) => {
        e.stopPropagation();
        turzx.renamingId = id;
        turzxRenderLibrary();
      });

      card.querySelector(".btn-tz-dup").addEventListener("click", async (e) => {
        e.stopPropagation();
        await turzxFlushSave();
        const fn = turzxApiFn("turzx_duplicate_layout");
        if (!fn) return;
        const oldKeys = new Set(Object.keys(state.cfg.turzx.layouts || {}));
        const res = await fn(id);
        if (res && res.ok && res.turzx) {
          state.cfg.turzx = res.turzx;
          const newId = res.id || Object.keys(res.turzx.layouts || {}).find((k) => !oldKeys.has(k));
          if (newId) turzx.editId = newId;
          turzx.selectedId = null;
          dockSetDirty("turzx-sub-main", true);
          turzxRenderAll();
          turzxFetchPreview(true);
          toast("Đã nhân bản bố cục.");
        } else {
          toast((res && res.error) || "Không nhân bản được bố cục.", true);
        }
      });

      card.querySelector(".btn-tz-del").addEventListener("click", async (e) => {
        e.stopPropagation();
        if (ids.length <= 1) return;
        await turzxFlushSave();
        const fn = turzxApiFn("turzx_delete_layout");
        if (!fn) return;
        const res = await fn(id);
        if (res && res.ok && res.turzx) {
          delete turzx.thumbs[id];
          state.cfg.turzx = res.turzx;
          if (turzx.editId === id) turzx.editId = null;
          turzx.selectedId = null;
          turzxEnsureEditId();
          dockSetDirty("turzx-sub-main", true);
          turzxRenderAll();
          turzxFetchPreview(true);
          toast("Đã xoá bố cục.");
        } else {
          toast((res && res.error) || "Không xoá được bố cục.", true);
        }
      });

      strip.appendChild(card);
    });
  }

  function turzxRenderAddToolbar() {
    const box = $("turzx-add-btns");
    if (!box) return;
    box.innerHTML = "";
    if (!turzx.types.length) {
      box.innerHTML = `<span class="title-hint">Đang tải danh sách widget...</span>`;
      return;
    }
    turzx.types.forEach((wt) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "turzx-add-btn";
      btn.dataset.wtype = wt.type;
      btn.textContent = `+ ${wt.label || wt.type}`;
      btn.addEventListener("click", () => turzxAddWidget(wt));
      box.appendChild(btn);
    });
  }

  function turzxNextWidgetId(layout) {
    const used = new Set((layout.widgets || []).map((w) => w.id));
    let n = (layout.widgets || []).length + 1;
    while (used.has(`w${n}`)) n++;
    return `w${n}`;
  }

  function turzxAddWidget(wt) {
    const layout = turzxCurrentLayout();
    if (!layout || !wt) return;
    turzxPushUndo(turzx.editId, layout, turzx.selectedId);

    const { cw, ch } = turzxCanvasDims(layout);
    const defSize = Array.isArray(wt.default_size) && wt.default_size.length === 2
      ? wt.default_size
      : [240, 120];
    const ww = Math.max(TURZX_MIN_SIZE, Math.min(cw, Number(defSize[0]) || 240));
    const wh = Math.max(TURZX_MIN_SIZE, Math.min(ch, Number(defSize[1]) || 120));
    const offset = ((layout.widgets.length % 6) * 24);
    const wx = turzxSnap8(Math.max(0, Math.min(cw - ww, Math.round((cw - ww) / 2) + offset)));
    const wy = turzxSnap8(Math.max(0, Math.min(ch - wh, Math.round((ch - wh) / 2) + offset)));
    const maxZ = layout.widgets.reduce((m, w) => Math.max(m, Number(w.z || 0)), -1);

    const props = {};
    (wt.props || []).forEach((p) => {
      if (p.default !== undefined) props[p.key] = turzxClone(p.default);
      else if (p.kind === "bool") props[p.key] = false;
      else if (p.kind === "color") props[p.key] = "#00e5ff";
      else if (p.kind === "select" && Array.isArray(p.options) && p.options.length) {
        const first = p.options[0];
        props[p.key] = typeof first === "object" ? first.value : first;
      } else if (p.kind === "font") {
        const fList = (Array.isArray(p.options) && p.options.length) ? p.options : (turzx.fonts.length ? turzx.fonts : TURZX_DEFAULT_FONTS);
        props[p.key] = typeof fList[0] === "object" ? fList[0].value : fList[0];
      } else {
        props[p.key] = "";
      }
    });

    const w = turzxClampWidget({
      id: turzxNextWidgetId(layout),
      type: wt.type,
      x: wx,
      y: wy,
      w: ww,
      h: wh,
      z: maxZ + 1,
      props,
    }, cw, ch);

    layout.widgets.push(w);
    turzx.selectedId = w.id;
    turzx.inspTab = "widget";
    turzxRenderOverlay();
    turzxRenderInspector();
    turzxQueueSave({ layouts: { [turzx.editId]: layout } }, { previewAfter: true, immediate: true });
  }

  function turzxDeleteSelectedWidget() {
    const layout = turzxCurrentLayout();
    if (!layout || !turzx.selectedId) return;
    const idx = layout.widgets.findIndex((w) => w.id === turzx.selectedId);
    if (idx < 0) return;
    turzxPushUndo(turzx.editId, layout, turzx.selectedId);
    layout.widgets.splice(idx, 1);
    turzx.selectedId = null;
    turzx.openSourceKey = null;
    turzxRenderOverlay();
    turzxRenderInspector();
    turzxQueueSave({ layouts: { [turzx.editId]: layout } }, { previewAfter: true, immediate: true });
  }

  function turzxDuplicateSelectedWidget() {
    const layout = turzxCurrentLayout();
    if (!layout || !turzx.selectedId) return;
    const orig = layout.widgets.find((w) => w.id === turzx.selectedId);
    if (!orig) return;
    turzxPushUndo(turzx.editId, layout, turzx.selectedId);
    const { cw, ch } = turzxCanvasDims(layout);
    const maxZ = layout.widgets.reduce((m, w) => Math.max(m, Number(w.z || 0)), -1);
    const copy = turzxClampWidget(Object.assign(turzxClone(orig), {
      id: turzxNextWidgetId(layout),
      x: Number(orig.x || 0) + 16,
      y: Number(orig.y || 0) + 16,
      z: maxZ + 1,
    }), cw, ch);
    layout.widgets.push(copy);
    turzx.selectedId = copy.id;
    turzx.inspTab = "widget";
    turzxRenderOverlay();
    turzxRenderInspector();
    turzxQueueSave({ layouts: { [turzx.editId]: layout } }, { previewAfter: true, immediate: true });
  }

  function turzxMoveZOrder(delta) {
    const layout = turzxCurrentLayout();
    if (!layout || !turzx.selectedId) return;
    const ordered = layout.widgets
      .map((w, i) => ({ w, i }))
      .sort((a, b) => (Number(a.w.z || 0) - Number(b.w.z || 0)) || (a.i - b.i))
      .map((x) => x.w);
    const pos = ordered.findIndex((w) => w.id === turzx.selectedId);
    const nextPos = pos + delta;
    if (pos < 0 || nextPos < 0 || nextPos >= ordered.length) return;
    turzxPushUndo(turzx.editId, layout, turzx.selectedId);
    const tmp = ordered[pos];
    ordered[pos] = ordered[nextPos];
    ordered[nextPos] = tmp;
    ordered.forEach((w, idx) => { w.z = idx; });
    turzxRenderOverlay();
    turzxRenderInspector();
    turzxQueueSave({ layouts: { [turzx.editId]: layout } }, { previewAfter: true, immediate: true });
  }

  // ------------------------- Canvas Fit & WYSIWYG Overlay -------------------------
  function turzxFitCanvas() {
    const wrap = $("turzx-stage-wrap");
    const box = $("turzx-canvas-box");
    const empty = $("turzx-empty-stage");
    const meta = $("turzx-canvas-meta");
    if (!wrap || !box) return;

    const layout = turzxCurrentLayout();
    if (!layout) {
      box.classList.add("hidden");
      if (empty) empty.classList.remove("hidden");
      if (meta) meta.textContent = "Chưa có bố cục";
      return;
    }
    box.classList.remove("hidden");
    if (empty) empty.classList.add("hidden");

    const { cw, ch } = turzxCanvasDims(layout);
    const pad = 20;
    const availW = Math.max(0, (wrap.clientWidth || 0) - pad);
    const availH = Math.max(0, (wrap.clientHeight || 0) - pad);
    const scale = (availW > 20 && availH > 20)
      ? Math.min(availW / cw, availH / ch)
      : (layout.orient === "portrait" ? 0.35 : 0.5);
    turzx.scale = scale;
    box.style.width = `${Math.max(120, Math.floor(cw * scale))}px`;
    box.style.height = `${Math.max(120, Math.floor(ch * scale))}px`;

    const isVideo = layout.background && layout.background.type === "video";
    box.classList.toggle("is-video-bg", !!isVideo);
    const vbd = $("turzx-video-backdrop");
    if (vbd) {
      vbd.classList.toggle("hidden", !isVideo);
      const vfn = $("turzx-video-fname");
      if (vfn) vfn.textContent = isVideo ? (turzxBaseName(layout.background.value) || "bg_rog.h264") : "";
    }

    if (meta) {
      meta.textContent = `${cw} × ${ch} · ${layout.orient === "portrait" ? "Dọc (9:16)" : "Ngang (16:9)"}${isVideo ? " · Nền video (lớp phủ RGBA)" : ""}`;
    }
  }

  function turzxRenderGuides(vGuides, hGuides, cw, ch) {
    const g = $("turzx-guides");
    if (!g) return;
    if (!vGuides.length && !hGuides.length) {
      g.innerHTML = "";
      return;
    }
    g.innerHTML =
      vGuides.map((x) => `<div class="turzx-guide-v" style="left:${((x / cw) * 100).toFixed(3)}%"></div>`).join("") +
      hGuides.map((y) => `<div class="turzx-guide-h" style="top:${((y / ch) * 100).toFixed(3)}%"></div>`).join("");
  }

  function turzxCollectSnapTargets(layout, excludeId, cw, ch) {
    const vx = [cw / 2];
    const hy = [ch / 2];
    (layout.widgets || []).forEach((o) => {
      if (o.id === excludeId) return;
      const ox = Number(o.x || 0), oy = Number(o.y || 0), ow = Number(o.w || 0), oh = Number(o.h || 0);
      vx.push(ox, ox + ow / 2, ox + ow);
      hy.push(oy, oy + oh / 2, oy + oh);
    });
    return { vx, hy };
  }

  function turzxApplyMoveSnap(nx, ny, w, h, targets, cw, ch, freeMode) {
    const vGuides = [], hGuides = [];
    if (freeMode) {
      return {
        x: Math.max(0, Math.min(cw - w, Math.round(nx))),
        y: Math.max(0, Math.min(ch - h, Math.round(ny))),
        vGuides,
        hGuides,
      };
    }

    let snappedX = null, bestDx = TURZX_ALIGN_TOL + 1, vLine = null;
    for (const tx of targets.vx) {
      const checks = [
        { d: Math.abs(nx - tx), val: tx },
        { d: Math.abs((nx + w / 2) - tx), val: tx - w / 2 },
        { d: Math.abs((nx + w) - tx), val: tx - w },
      ];
      for (const c of checks) {
        if (c.d <= TURZX_ALIGN_TOL && c.d < bestDx) {
          bestDx = c.d;
          snappedX = Math.round(c.val);
          vLine = tx;
        }
      }
    }
    if (vLine != null) vGuides.push(vLine);
    const fx = snappedX != null ? snappedX : turzxSnap8(nx);

    let snappedY = null, bestDy = TURZX_ALIGN_TOL + 1, hLine = null;
    for (const ty of targets.hy) {
      const checks = [
        { d: Math.abs(ny - ty), val: ty },
        { d: Math.abs((ny + h / 2) - ty), val: ty - h / 2 },
        { d: Math.abs((ny + h) - ty), val: ty - h },
      ];
      for (const c of checks) {
        if (c.d <= TURZX_ALIGN_TOL && c.d < bestDy) {
          bestDy = c.d;
          snappedY = Math.round(c.val);
          hLine = ty;
        }
      }
    }
    if (hLine != null) hGuides.push(hLine);
    const fy = snappedY != null ? snappedY : turzxSnap8(ny);

    return {
      x: Math.max(0, Math.min(cw - w, fx)),
      y: Math.max(0, Math.min(ch - h, fy)),
      vGuides,
      hGuides,
    };
  }

  function turzxSnapEdge(val, targetList, freeMode) {
    if (freeMode) return { val: Math.round(val), guide: null };
    let bestD = TURZX_ALIGN_TOL + 1, snapped = null;
    for (const t of targetList) {
      const d = Math.abs(val - t);
      if (d <= TURZX_ALIGN_TOL && d < bestD) {
        bestD = d;
        snapped = Math.round(t);
      }
    }
    if (snapped != null) return { val: snapped, guide: snapped };
    return { val: turzxSnap8(val), guide: null };
  }

  function turzxStartDrag(ev, wid, mode, boxEl) {
    const layout = turzxCurrentLayout();
    const widget = layout && (layout.widgets || []).find((x) => x.id === wid);
    const canvasBox = $("turzx-canvas-box");
    if (!layout || !widget || !canvasBox) return;

    const { cw, ch } = turzxCanvasDims(layout);
    const rect = canvasBox.getBoundingClientRect ? canvasBox.getBoundingClientRect() : { width: 0, height: 0 };
    const scaleX = rect.width > 0 ? (cw / rect.width) : (turzx.scale > 0 ? 1 / turzx.scale : 1);
    const scaleY = rect.height > 0 ? (ch / rect.height) : (turzx.scale > 0 ? 1 / turzx.scale : 1);

    const startClientX = ev.clientX;
    const startClientY = ev.clientY;
    const orig = { x: Number(widget.x || 0), y: Number(widget.y || 0), w: Number(widget.w || 100), h: Number(widget.h || 60) };
    let cur = Object.assign({}, orig);
    const snapshotBefore = turzxClone(layout);
    const targets = turzxCollectSnapTargets(layout, wid, cw, ch);
    const hud = $("turzx-drag-hud");
    let moved = false;

    turzx.dragging = true;
    state.activeDrag = true;
    if (boxEl && boxEl.setPointerCapture && ev.pointerId != null) {
      try { boxEl.setPointerCapture(ev.pointerId); } catch (_) {}
    }

    const updateVisual = () => {
      boxEl.style.left = `${(cur.x / cw) * 100}%`;
      boxEl.style.top = `${(cur.y / ch) * 100}%`;
      boxEl.style.width = `${(cur.w / cw) * 100}%`;
      boxEl.style.height = `${(cur.h / ch) * 100}%`;
      if (hud) {
        hud.classList.remove("hidden");
        hud.textContent = `X:${cur.x}  Y:${cur.y}  W:${cur.w}  H:${cur.h}`;
      }
      // Cap nhat o nhap X/Y/W/H truc tiep neu dang mo bang thuoc tinh
      [["tz-geom-x", cur.x], ["tz-geom-y", cur.y], ["tz-geom-w", cur.w], ["tz-geom-h", cur.h]].forEach(([id, v]) => {
        const inp = $(id);
        if (inp && document.activeElement !== inp) inp.value = String(v);
      });
    };

    const onMove = (me) => {
      const dx = (me.clientX - startClientX) * scaleX;
      const dy = (me.clientY - startClientY) * scaleY;
      if (!moved && Math.abs(dx) < 0.5 && Math.abs(dy) < 0.5) return;
      moved = true;
      const free = !!me.shiftKey;

      if (mode === "move") {
        const r = turzxApplyMoveSnap(orig.x + dx, orig.y + dy, orig.w, orig.h, targets, cw, ch, free);
        cur.x = r.x;
        cur.y = r.y;
        turzxRenderGuides(r.vGuides, r.hGuides, cw, ch);
      } else {
        let x1 = orig.x, y1 = orig.y, x2 = orig.x + orig.w, y2 = orig.y + orig.h;
        const vGuides = [], hGuides = [];
        if (mode.includes("w")) {
          const s = turzxSnapEdge(Math.max(0, Math.min(x2 - TURZX_MIN_SIZE, orig.x + dx)), targets.vx, free);
          x1 = Math.max(0, Math.min(x2 - TURZX_MIN_SIZE, s.val));
          if (s.guide != null) vGuides.push(s.guide);
        }
        if (mode.includes("e")) {
          const s = turzxSnapEdge(Math.min(cw, Math.max(x1 + TURZX_MIN_SIZE, orig.x + orig.w + dx)), targets.vx, free);
          x2 = Math.min(cw, Math.max(x1 + TURZX_MIN_SIZE, s.val));
          if (s.guide != null) vGuides.push(s.guide);
        }
        if (mode.includes("n")) {
          const s = turzxSnapEdge(Math.max(0, Math.min(y2 - TURZX_MIN_SIZE, orig.y + dy)), targets.hy, free);
          y1 = Math.max(0, Math.min(y2 - TURZX_MIN_SIZE, s.val));
          if (s.guide != null) hGuides.push(s.guide);
        }
        if (mode.includes("s")) {
          const s = turzxSnapEdge(Math.min(ch, Math.max(y1 + TURZX_MIN_SIZE, orig.y + orig.h + dy)), targets.hy, free);
          y2 = Math.min(ch, Math.max(y1 + TURZX_MIN_SIZE, s.val));
          if (s.guide != null) hGuides.push(s.guide);
        }
        cur = { x: Math.round(x1), y: Math.round(y1), w: Math.round(x2 - x1), h: Math.round(y2 - y1) };
        turzxRenderGuides(vGuides, hGuides, cw, ch);
      }
      updateVisual();
    };

    const onUp = () => {
      turzx.dragging = false;
      state.activeDrag = false;
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
      turzxRenderGuides([], [], cw, ch);
      if (hud) hud.classList.add("hidden");

      const changed = cur.x !== orig.x || cur.y !== orig.y || cur.w !== orig.w || cur.h !== orig.h;
      const liveLay = turzxCurrentLayout();
      const liveW = liveLay && (liveLay.widgets || []).find((x) => x.id === wid);
      if (changed && liveLay && liveW) {
        turzxPushUndo(turzx.editId, snapshotBefore, wid);
        liveW.x = cur.x;
        liveW.y = cur.y;
        liveW.w = cur.w;
        liveW.h = cur.h;
        turzxRenderOverlay();
        turzxRenderInspector();
        turzxQueueSave({ layouts: { [turzx.editId]: liveLay } }, { previewAfter: true, immediate: true });
      }
    };

    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onUp);
  }

  function turzxRenderOverlay() {
    const ov = $("turzx-overlay");
    if (!ov) return;
    ov.innerHTML = "";
    const layout = turzxCurrentLayout();
    if (!layout) return;

    const { cw, ch } = turzxCanvasDims(layout);
    const ordered = (layout.widgets || [])
      .map((w, i) => ({ w, i }))
      .sort((a, b) => (Number(a.w.z || 0) - Number(b.w.z || 0)) || (a.i - b.i))
      .map((x) => x.w);

    ordered.forEach((w, idx) => {
      const sel = w.id === turzx.selectedId;
      const def = turzxTypeDef(w.type);
      const tagLabel = (def && def.label) || w.type;

      const box = document.createElement("div");
      box.className = "turzx-wbox" + (sel ? " selected" : "");
      box.dataset.wid = w.id;
      box.style.left = `${(Number(w.x || 0) / cw) * 100}%`;
      box.style.top = `${(Number(w.y || 0) / ch) * 100}%`;
      box.style.width = `${(Number(w.w || 100) / cw) * 100}%`;
      box.style.height = `${(Number(w.h || 60) / ch) * 100}%`;
      box.style.zIndex = String(10 + idx);

      box.innerHTML = `
        <span class="turzx-wbox-tag">${esc(tagLabel)}</span>
        <span class="turzx-handle" data-h="nw"></span>
        <span class="turzx-handle" data-h="ne"></span>
        <span class="turzx-handle" data-h="sw"></span>
        <span class="turzx-handle" data-h="se"></span>
      `;

      const wid = w.id;
      box.addEventListener("pointerdown", (ev) => {
        if (ev.button != null && ev.button !== 0) return;
        ev.stopPropagation();
        const hEl = ev.target && ev.target.closest ? ev.target.closest(".turzx-handle") : null;
        const mode = hEl ? hEl.dataset.h : "move";
        if (turzx.selectedId !== wid || turzx.inspTab !== "widget") {
          turzx.selectedId = wid;
          turzx.inspTab = "widget";
          turzx.openSourceKey = null;
          ov.querySelectorAll(".turzx-wbox").forEach((el) => el.classList.toggle("selected", el.dataset.wid === wid));
          turzxRenderInspector();
        }
        turzxStartDrag(ev, wid, mode, box);
      });

      ov.appendChild(box);
    });
  }

  // ------------------------- Dynamic Properties Inspector -------------------------
  function turzxRenderInspector() {
    document.querySelectorAll("#turzx-insp-seg button").forEach((b) => {
      b.classList.toggle("active", b.dataset.it === turzx.inspTab);
    });
    const body = $("turzx-insp-body");
    if (!body) return;
    body.innerHTML = "";

    const layout = turzxCurrentLayout();
    if (!layout) {
      body.innerHTML = `<div class="turzx-note">Chưa có bố cục để chỉnh sửa.</div>`;
      return;
    }

    if (turzx.inspTab === "layout") {
      turzxRenderLayoutInspector(body, layout);
    } else {
      turzxRenderWidgetInspector(body, layout);
    }
  }

  function turzxRenderWidgetInspector(body, layout) {
    const widget = (layout.widgets || []).find((w) => w.id === turzx.selectedId);
    if (!widget) {
      body.innerHTML = `
        <div class="turzx-note">Bấm vào một widget trên màn hình để chỉnh thuộc tính, hoặc thêm widget mới từ thanh công cụ phía trên.</div>
        <button class="glass-pill pill-sm" id="btn-tz-go-layout" type="button" style="align-self:flex-start">Chỉnh bố cục &amp; nền</button>
      `;
      const btn = body.querySelector("#btn-tz-go-layout");
      if (btn) btn.addEventListener("click", () => { turzx.inspTab = "layout"; turzxRenderInspector(); });
      return;
    }

    const { cw, ch } = turzxCanvasDims(layout);
    const def = turzxTypeDef(widget.type);
    const ordered = layout.widgets
      .map((w, i) => ({ w, i }))
      .sort((a, b) => (Number(a.w.z || 0) - Number(b.w.z || 0)) || (a.i - b.i))
      .map((x) => x.w);
    const layerIdx = ordered.findIndex((w) => w.id === widget.id);

    // Header
    const head = document.createElement("div");
    head.className = "turzx-insp-head";
    head.innerHTML = `
      <div class="turzx-insp-title" title="${esc(widget.id)}">${esc((def && def.label) || widget.type)}</div>
      <div class="inline-actions" style="gap:4px">
        <button class="turzx-card-btn" id="btn-tz-w-dup" type="button" title="Nhân bản (Ctrl+D)">&#10697;</button>
        <button class="turzx-card-btn danger" id="btn-tz-w-del" type="button" title="Xoá (Delete)">&#10005;</button>
      </div>
    `;
    head.querySelector("#btn-tz-w-dup").addEventListener("click", turzxDuplicateSelectedWidget);
    head.querySelector("#btn-tz-w-del").addEventListener("click", turzxDeleteSelectedWidget);
    body.appendChild(head);

    // Geometry: X, Y, W, H
    const wid = widget.id;
    const geomWrap = document.createElement("div");
    geomWrap.className = "turzx-geom-grid";
    [
      { k: "x", lbl: "X", id: "tz-geom-x", val: widget.x },
      { k: "y", lbl: "Y", id: "tz-geom-y", val: widget.y },
      { k: "w", lbl: "W", id: "tz-geom-w", val: widget.w },
      { k: "h", lbl: "H", id: "tz-geom-h", val: widget.h },
    ].forEach((f) => {
      const cell = document.createElement("label");
      cell.className = "turzx-geom-field";
      cell.innerHTML = `<span>${f.lbl}</span><input type="number" id="${f.id}" value="${Math.round(Number(f.val || 0))}" />`;
      const inp = cell.querySelector("input");
      inp.addEventListener("change", () => {
        const liveLay = turzxCurrentLayout();
        const liveW = liveLay && (liveLay.widgets || []).find((x) => x.id === wid);
        if (!liveLay || !liveW) return;
        const dims = turzxCanvasDims(liveLay);
        turzxPushUndo(turzx.editId, liveLay, wid);
        liveW[f.k] = Number(inp.value);
        turzxClampWidget(liveW, dims.cw, dims.ch);
        inp.value = String(liveW[f.k]);
        turzxRenderOverlay();
        turzxQueueSave({ layouts: { [turzx.editId]: liveLay } }, { previewAfter: true });
      });
      geomWrap.appendChild(cell);
    });
    body.appendChild(geomWrap);

    // Z-order row
    const zRow = document.createElement("div");
    zRow.className = "turzx-z-row";
    zRow.innerHTML = `
      <span class="turzx-z-lbl">Lớp ${layerIdx + 1} / ${ordered.length}</span>
      <div class="inline-actions" style="gap:4px">
        <button class="glass-pill pill-sm turzx-mini-btn" id="btn-tz-z-down" type="button" ${layerIdx <= 0 ? "disabled" : ""}>Xuống</button>
        <button class="glass-pill pill-sm turzx-mini-btn" id="btn-tz-z-up" type="button" ${layerIdx >= ordered.length - 1 ? "disabled" : ""}>Lên</button>
      </div>
    `;
    zRow.querySelector("#btn-tz-z-down").addEventListener("click", () => turzxMoveZOrder(-1));
    zRow.querySelector("#btn-tz-z-up").addEventListener("click", () => turzxMoveZOrder(1));
    body.appendChild(zRow);

    const sep = document.createElement("div");
    sep.className = "hairline hairline-tight";
    body.appendChild(sep);

    // Dynamic props from widget type schema
    if (!widget.props || typeof widget.props !== "object") widget.props = {};
    const propsSchema = (def && Array.isArray(def.props)) ? def.props : [];
    if (!propsSchema.length) {
      const note = document.createElement("div");
      note.className = "turzx-note";
      note.textContent = def ? "Widget này không có thuộc tính tuỳ chỉnh thêm." : `Không có định nghĩa thuộc tính cho kiểu "${widget.type}".`;
      body.appendChild(note);
      return;
    }

    const commitProp = (key, val, opts = {}) => {
      const liveLay = turzxCurrentLayout();
      const liveW = liveLay && (liveLay.widgets || []).find((x) => x.id === wid);
      if (!liveLay || !liveW) return;
      if (!liveW.props || typeof liveW.props !== "object") liveW.props = {};
      if (opts.undo !== false) turzxPushUndo(turzx.editId, liveLay, wid);
      liveW.props[key] = val;
      turzxQueueSave({ layouts: { [turzx.editId]: liveLay } }, { previewAfter: true, immediate: !!opts.immediate });
    };

    propsSchema.forEach((p) => {
      const curVal = widget.props[p.key] !== undefined ? widget.props[p.key] : p.default;
      const field = document.createElement("div");
      field.className = "turzx-prop-field";
      field.dataset.propKey = p.key;
      field.dataset.propKind = p.kind;

      if (p.kind === "bool") {
        const checked = !!curVal;
        field.innerHTML = `
          <div class="turzx-prop-row">
            <span class="field-label">${esc(p.label || p.key)}</span>
            <button class="watch-switch" type="button" role="switch" aria-checked="${checked}"><span class="knob"></span></button>
          </div>
        `;
        const sw = field.querySelector("button");
        sw.addEventListener("click", () => {
          const next = sw.getAttribute("aria-checked") !== "true";
          setSwitch(sw, next);
          commitProp(p.key, next);
        });
      } else if (p.kind === "color") {
        const strVal = String(curVal || "#00e5ff");
        const hex6 = /^#[0-9a-fA-F]{6}$/.test(strVal) ? strVal : (/^#[0-9a-fA-F]{6}/.test(strVal) ? strVal.slice(0, 7) : "#00e5ff");
        field.innerHTML = `
          <span class="field-label">${esc(p.label || p.key)}</span>
          <div class="turzx-color-row">
            <input class="color-input" type="color" value="${esc(hex6)}" />
            <input class="glass-input turzx-color-hex" type="text" value="${esc(strVal)}" />
          </div>
          <div class="turzx-swatches-mini">
            ${SWATCHES.map((sw) => `<button type="button" class="swatch-btn" data-sw="${sw}" style="background:${sw}" title="${sw}"></button>`).join("")}
          </div>
        `;
        const colInp = field.querySelector('input[type="color"]');
        const hexInp = field.querySelector(".turzx-color-hex");
        let colorUndoPushed = false;
        colInp.addEventListener("input", () => {
          hexInp.value = colInp.value;
          commitProp(p.key, colInp.value, { undo: !colorUndoPushed });
          colorUndoPushed = true;
        });
        colInp.addEventListener("change", () => { colorUndoPushed = false; });
        hexInp.addEventListener("change", () => {
          const v = hexInp.value.trim();
          if (/^#[0-9a-fA-F]{6}$/.test(v)) colInp.value = v;
          commitProp(p.key, v);
        });
        field.querySelectorAll(".swatch-btn").forEach((b) => {
          b.addEventListener("click", () => {
            colInp.value = b.dataset.sw;
            hexInp.value = b.dataset.sw;
            commitProp(p.key, b.dataset.sw);
          });
        });
      } else if (p.kind === "number") {
        field.innerHTML = `<span class="field-label">${esc(p.label || p.key)}</span>`;
        const inp = document.createElement("input");
        inp.type = "number";
        inp.className = "glass-input";
        if (p.min != null) inp.min = String(p.min);
        if (p.max != null) inp.max = String(p.max);
        if (p.step != null) inp.step = String(p.step);
        inp.value = curVal != null ? String(curVal) : "";
        let numUndoPushed = false;
        inp.addEventListener("input", () => {
          if (inp.value === "") return;
          const n = Number(inp.value);
          if (!Number.isFinite(n)) return;
          commitProp(p.key, n, { undo: !numUndoPushed });
          numUndoPushed = true;
        });
        inp.addEventListener("change", () => { numUndoPushed = false; });
        field.appendChild(inp);
      } else if (p.kind === "select" || p.kind === "font") {
        field.innerHTML = `<span class="field-label">${esc(p.label || p.key)}</span>`;
        const sel = document.createElement("select");
        sel.className = "glass-select";
        const rawOpts = (Array.isArray(p.options) && p.options.length)
          ? p.options
          : (p.kind === "font" ? (turzx.fonts.length ? turzx.fonts : TURZX_DEFAULT_FONTS) : []);
        let hasCur = false;
        rawOpts.forEach((opt) => {
          const o = document.createElement("option");
          const val = typeof opt === "object" && opt !== null ? opt.value : opt;
          const lbl = typeof opt === "object" && opt !== null ? (opt.label || opt.value) : opt;
          o.value = String(val);
          o.textContent = String(lbl);
          if (String(val) === String(curVal ?? "")) { o.selected = true; hasCur = true; }
          sel.appendChild(o);
        });
        if (curVal != null && curVal !== "" && !hasCur) {
          const o = document.createElement("option");
          o.value = String(curVal);
          o.textContent = String(curVal);
          o.selected = true;
          sel.prepend(o);
        }
        sel.addEventListener("change", () => commitProp(p.key, sel.value));
        field.appendChild(sel);
      } else if (p.kind === "file") {
        const fname = turzxBaseName(curVal) || "Chưa chọn tệp";
        field.innerHTML = `
          <span class="field-label">${esc(p.label || p.key)}</span>
          <div class="turzx-file-row">
            <span class="turzx-file-name" title="${esc(curVal || "")}">${esc(fname)}</span>
            <button class="glass-pill pill-sm turzx-mini-btn btn-tz-pick" type="button">Chọn...</button>
            ${curVal ? `<button class="turzx-card-btn btn-tz-clr" type="button" title="Xoá đường dẫn">&#10005;</button>` : ""}
          </div>
        `;
        field.querySelector(".btn-tz-pick").addEventListener("click", async () => {
          const fn = turzxApiFn("turzx_pick_file");
          if (!fn) return;
          const pickKind = p.file_kind || p.accept || "image";
          const res = await fn(pickKind);
          if (res && res.ok && res.path) {
            commitProp(p.key, res.path, { immediate: true });
            turzxRenderInspector();
          }
        });
        const clr = field.querySelector(".btn-tz-clr");
        if (clr) {
          clr.addEventListener("click", () => {
            commitProp(p.key, "", { immediate: true });
            turzxRenderInspector();
          });
        }
      } else if (p.kind === "source") {
        field.appendChild(turzxBuildSourcePicker(p, curVal, (nextKey) => {
          commitProp(p.key, nextKey, { immediate: true });
          turzx.openSourceKey = null;
          turzxRenderInspector();
        }));
      } else {
        // Default: text
        field.innerHTML = `<span class="field-label">${esc(p.label || p.key)}</span>`;
        const inp = document.createElement("input");
        inp.type = "text";
        inp.className = "glass-input";
        inp.value = curVal != null ? String(curVal) : "";
        let txtUndoPushed = false;
        inp.addEventListener("input", () => {
          commitProp(p.key, inp.value, { undo: !txtUndoPushed });
          txtUndoPushed = true;
        });
        inp.addEventListener("change", () => { txtUndoPushed = false; });
        field.appendChild(inp);
      }

      body.appendChild(field);
    });
  }

  function turzxFormatSourceVal(s) {
    if (!s || s.value == null || s.value === "") return "--";
    const u = s.unit ? ` ${s.unit}` : "";
    return `${s.value}${u}`;
  }

  function turzxBuildSourcePicker(prop, curKey, onSelect) {
    const wrap = document.createElement("div");
    wrap.className = "turzx-src-picker";
    const curSrc = turzx.sources.find((s) => s.key === curKey);
    const isOpen = turzx.openSourceKey === prop.key;

    const lbl = document.createElement("span");
    lbl.className = "field-label";
    lbl.textContent = prop.label || prop.key;
    wrap.appendChild(lbl);

    const trig = document.createElement("button");
    trig.type = "button";
    trig.className = "turzx-src-trigger";
    trig.innerHTML = `
      <span class="turzx-src-trig-lbl">${esc(curSrc ? curSrc.label : (curKey || "(Chọn nguồn dữ liệu)"))}</span>
      <span class="turzx-src-trig-val">${esc(curSrc ? turzxFormatSourceVal(curSrc) : "")}</span>
      <span>&#9662;</span>
    `;
    trig.addEventListener("click", async () => {
      if (turzx.openSourceKey === prop.key) {
        turzx.openSourceKey = null;
        turzxRenderInspector();
      } else {
        turzx.openSourceKey = prop.key;
        turzx.sourceQuery = "";
        await turzxLoadSources();
        turzxRenderInspector();
      }
    });
    wrap.appendChild(trig);

    if (isOpen) {
      const pop = document.createElement("div");
      pop.className = "turzx-src-pop";
      const search = document.createElement("input");
      search.type = "text";
      search.className = "glass-input turzx-src-search";
      search.placeholder = "Tìm cảm biến theo tên hoặc nhóm...";
      search.value = turzx.sourceQuery;

      const list = document.createElement("div");
      list.className = "turzx-src-list";

      const renderList = (q) => {
        list.innerHTML = "";
        const nq = turzxNormText(q);
        const groups = new Map();
        turzx.sources.forEach((s) => {
          if (nq) {
            const hay = turzxNormText(`${s.group || ""} ${s.label || ""} ${s.key || ""}`);
            if (!hay.includes(nq)) return;
          }
          const g = s.group || "Khác";
          if (!groups.has(g)) groups.set(g, []);
          groups.get(g).push(s);
        });

        if (!nq) {
          const emptyBtn = document.createElement("button");
          emptyBtn.type = "button";
          emptyBtn.className = "turzx-src-opt" + (!curKey ? " active" : "");
          emptyBtn.innerHTML = `<span class="turzx-src-opt-name">(Trống)</span><span class="turzx-src-opt-val"></span>`;
          emptyBtn.addEventListener("click", () => onSelect(""));
          list.appendChild(emptyBtn);
        }

        if (!groups.size) {
          list.innerHTML += `<div class="turzx-note" style="padding:6px">Không tìm thấy nguồn phù hợp.</div>`;
          return;
        }

        groups.forEach((items, gName) => {
          const gh = document.createElement("div");
          gh.className = "turzx-src-grp";
          gh.textContent = gName;
          list.appendChild(gh);
          items.forEach((s) => {
            const opt = document.createElement("button");
            opt.type = "button";
            opt.className = "turzx-src-opt" + (s.key === curKey ? " active" : "");
            opt.dataset.skey = s.key;
            opt.innerHTML = `
              <span class="turzx-src-opt-name" title="${esc(s.key)}">${esc(s.label || s.key)}</span>
              <span class="turzx-src-opt-val">${esc(turzxFormatSourceVal(s))}</span>
            `;
            opt.addEventListener("click", () => onSelect(s.key));
            list.appendChild(opt);
          });
        });
      };

      search.addEventListener("input", () => {
        turzx.sourceQuery = search.value;
        renderList(search.value);
      });
      renderList(turzx.sourceQuery);

      pop.append(search, list);
      wrap.appendChild(pop);
      setTimeout(() => search.focus(), 0);
    }

    return wrap;
  }

  function turzxRenderLayoutInspector(body, layout) {
    const info = turzx.info || {};
    const bg = layout.background;
    const isPortrait = layout.orient === "portrait";
    const supportsVideo = !!info.video;
    const showVideoBtn = supportsVideo || bg.type === "video";
    const videoBlocked = isPortrait;

    const mutateLayout = (fn, opts = {}) => {
      const liveLay = turzxCurrentLayout();
      if (!liveLay) return null;
      turzxEnsureLayoutShape(liveLay, turzx.editId);
      if (opts.undo !== false) turzxPushUndo(turzx.editId, liveLay, turzx.selectedId);
      fn(liveLay);
      turzxQueueSave({ layouts: { [turzx.editId]: liveLay } }, { previewAfter: opts.previewAfter !== false, immediate: !!opts.immediate });
      return liveLay;
    };

    // Layout Name
    const nameField = document.createElement("div");
    nameField.className = "turzx-prop-field";
    nameField.innerHTML = `
      <span class="field-label">Tên bố cục</span>
      <input class="glass-input" id="tz-lay-name" type="text" value="${esc(layout.name)}" />
    `;
    nameField.querySelector("#tz-lay-name").addEventListener("change", (e) => {
      const live = turzxCurrentLayout();
      const next = e.target.value.trim();
      if (!live || !next || next === live.name) { if (live) e.target.value = live.name; return; }
      mutateLayout((l) => { l.name = next; }, { previewAfter: false });
      turzxRenderTopbar();
      turzxRenderLibrary();
    });
    body.appendChild(nameField);

    // Orientation
    const oriField = document.createElement("div");
    oriField.className = "turzx-prop-field";
    oriField.innerHTML = `
      <span class="field-label">Hướng bố cục</span>
      <div class="seg-trough seg-compact" id="tz-lay-orient">
        <button type="button" data-ori="landscape" class="${!isPortrait ? "active" : ""}">Ngang (1280×720)</button>
        <button type="button" data-ori="portrait" class="${isPortrait ? "active" : ""}">Dọc (720×1280)</button>
      </div>
    `;
    oriField.querySelectorAll("button").forEach((b) => {
      b.addEventListener("click", () => {
        const live = turzxCurrentLayout();
        const nextOri = b.dataset.ori;
        if (!live || nextOri === live.orient) return;
        mutateLayout((l) => {
          l.orient = nextOri;
          const { cw, ch } = turzxCanvasDims(l);
          (l.widgets || []).forEach((w) => turzxClampWidget(w, cw, ch));
        }, { immediate: true });
        turzxRenderLibrary();
        turzxFitCanvas();
        turzxRenderOverlay();
        turzxRenderInspector();
      });
    });
    body.appendChild(oriField);

    const sep = document.createElement("div");
    sep.className = "hairline hairline-tight";
    body.appendChild(sep);

    // Background Type
    const bgField = document.createElement("div");
    bgField.className = "turzx-prop-field";
    bgField.innerHTML = `
      <span class="field-label">Nền bố cục</span>
      <div class="turzx-bg-types" id="tz-bg-types">
        <button type="button" class="turzx-bg-btn${bg.type === "color" ? " active" : ""}" data-bgt="color">Màu nền</button>
        <button type="button" class="turzx-bg-btn${bg.type === "image" ? " active" : ""}" data-bgt="image">Ảnh</button>
        <button type="button" class="turzx-bg-btn${bg.type === "gif" ? " active" : ""}" data-bgt="gif">GIF</button>
        ${showVideoBtn ? `<button type="button" class="turzx-bg-btn${bg.type === "video" ? " active" : ""}" data-bgt="video" ${videoBlocked ? "disabled" : ""} title="${videoBlocked ? "Nền video chỉ dùng ở bố cục ngang" : "Video H.264 phát lặp trên màn"}">Video</button>` : ""}
      </div>
      ${showVideoBtn && videoBlocked ? `<div class="turzx-note warn">Nền video chỉ hỗ trợ bố cục ngang (1280×720). Chuyển sang hướng Ngang để chọn video.</div>` : ""}
    `;
    bgField.querySelectorAll("button").forEach((b) => {
      b.addEventListener("click", () => {
        if (b.disabled) return;
        const live = turzxCurrentLayout();
        const nextType = b.dataset.bgt;
        if (!live || nextType === live.background.type) return;
        mutateLayout((l) => {
          l.background.type = nextType;
          if (nextType === "color" && !/^#/.test(l.background.value || "")) l.background.value = "#05070c";
          if (nextType === "video" && !/\.(h264|mp4)$/i.test(l.background.value || "")) l.background.value = "bg_rog.h264";
        }, { immediate: true });
        turzxFitCanvas();
        turzxRenderInspector();
      });
    });
    body.appendChild(bgField);

    // Background Value Controls
    if (bg.type === "color") {
      const colVal = /^#[0-9a-fA-F]{6}$/.test(bg.value || "") ? bg.value : "#05070c";
      const cf = document.createElement("div");
      cf.className = "turzx-prop-field";
      cf.innerHTML = `
        <span class="field-label">Màu nền</span>
        <div class="turzx-color-row">
          <input class="color-input" id="tz-bg-col" type="color" value="${esc(colVal)}" />
          <input class="glass-input turzx-color-hex" id="tz-bg-hex" type="text" value="${esc(colVal)}" />
        </div>
        <div class="turzx-swatches-mini">
          ${["#05070c", "#101420", "#1a0b12", "#0b1a16", "#f4f6fa", ...SWATCHES.slice(0, 3)].map((sw) => `<button type="button" class="swatch-btn" data-sw="${sw}" style="background:${sw}" title="${sw}"></button>`).join("")}
        </div>
      `;
      const ci = cf.querySelector("#tz-bg-col");
      const hi = cf.querySelector("#tz-bg-hex");
      let bgUndoPushed = false;
      ci.addEventListener("input", () => {
        hi.value = ci.value;
        mutateLayout((l) => { l.background.value = ci.value; }, { undo: !bgUndoPushed });
        bgUndoPushed = true;
      });
      ci.addEventListener("change", () => { bgUndoPushed = false; });
      hi.addEventListener("change", () => {
        const v = hi.value.trim();
        const live = turzxCurrentLayout();
        if (!/^#[0-9a-fA-F]{6}$/.test(v)) { if (live) hi.value = live.background.value; return; }
        ci.value = v;
        mutateLayout((l) => { l.background.value = v; });
      });
      cf.querySelectorAll(".swatch-btn").forEach((b) => {
        b.addEventListener("click", () => {
          ci.value = b.dataset.sw;
          hi.value = b.dataset.sw;
          mutateLayout((l) => { l.background.value = b.dataset.sw; });
        });
      });
      body.appendChild(cf);
    } else if (bg.type === "image" || bg.type === "gif") {
      const bgKind = bg.type;
      const ff = document.createElement("div");
      ff.className = "turzx-prop-field";
      ff.innerHTML = `
        <span class="field-label">${bgKind === "gif" ? "Tệp ảnh động GIF" : "Tệp hình nền"}</span>
        <div class="turzx-file-row">
          <span class="turzx-file-name" title="${esc(bg.value || "")}">${esc(turzxBaseName(bg.value) || "Chưa chọn tệp")}</span>
          <button class="glass-pill pill-sm turzx-mini-btn" id="btn-tz-bg-pick" type="button">Chọn tệp...</button>
        </div>
        <span class="field-label" style="margin-top:4px">Cách co khung</span>
        <select class="glass-select" id="sel-tz-bg-fit">
          <option value="cover">Cắt vừa màn (cover)</option>
          <option value="contain">Giữ toàn bộ (contain)</option>
          <option value="stretch">Kéo giãn (stretch)</option>
        </select>
      `;
      const fitSel = ff.querySelector("#sel-tz-bg-fit");
      fitSel.value = bg.fit || "cover";
      fitSel.addEventListener("change", () => {
        mutateLayout((l) => { l.background.fit = fitSel.value; }, { immediate: true });
      });
      ff.querySelector("#btn-tz-bg-pick").addEventListener("click", async () => {
        const fn = turzxApiFn("turzx_pick_file");
        if (!fn) return;
        const res = await fn(bgKind);
        if (res && res.ok && res.path) {
          mutateLayout((l) => { l.background.value = res.path; }, { immediate: true });
          turzxRenderInspector();
        }
      });
      body.appendChild(ff);
    } else if (bg.type === "video") {
      const canMp4 = !!(info && info.video_convert);
      const vf = document.createElement("div");
      vf.className = "turzx-prop-field";
      vf.innerHTML = `
        <span class="field-label">Tệp video nền (${canMp4 ? ".h264 / .mp4" : ".h264"})</span>
        <div class="turzx-file-row">
          <span class="turzx-file-name" title="${esc(bg.value || "")}">${esc(turzxBaseName(bg.value) || "bg_rog.h264")}</span>
          <button class="glass-pill pill-sm turzx-mini-btn" id="btn-tz-vid-pick" type="button" ${videoBlocked ? "disabled" : ""}>Chọn video...</button>
        </div>
        <button class="glass-pill pill-sm turzx-mini-btn" id="btn-tz-vid-def" type="button" style="align-self:flex-start" ${videoBlocked ? "disabled" : ""}>Dùng mặc định (bg_rog.h264)</button>
        <div class="turzx-note">
          ${canMp4
            ? "Hỗ trợ tệp .h264 hoặc .mp4 (tự chuyển sang H.264). Firmware màn tự phát lặp; ảnh xem trước chỉ hiện lớp phủ widget trong suốt."
            : "Chọn tệp H.264 thô (.h264). Firmware màn tự phát lặp; ảnh xem trước chỉ hiện lớp phủ widget trong suốt."}
        </div>
      `;
      vf.querySelector("#btn-tz-vid-pick").addEventListener("click", async () => {
        if (videoBlocked) return;
        const fn = turzxApiFn("turzx_pick_file");
        if (!fn) return;
        const res = await fn("video");
        if (res && res.ok && res.path) {
          mutateLayout((l) => { l.background.value = res.path; }, { immediate: true });
          turzxFitCanvas();
          turzxRenderInspector();
        }
      });
      vf.querySelector("#btn-tz-vid-def").addEventListener("click", () => {
        if (videoBlocked) return;
        mutateLayout((l) => { l.background.value = "bg_rog.h264"; }, { immediate: true });
        turzxFitCanvas();
        turzxRenderInspector();
      });
      body.appendChild(vf);
    }
  }

  async function turzxOpenTemplatesModal() {
    const modal = $("turzx-tpl-modal");
    const grid = $("turzx-tpl-grid");
    if (!modal || !grid) return;
    modal.classList.remove("hidden");
    grid.innerHTML = `<div class="turzx-note">Đang tải danh sách mẫu có sẵn...</div>`;
    const fn = turzxApiFn("turzx_templates");
    if (!fn) {
      grid.innerHTML = `<div class="turzx-note">Backend chưa hỗ trợ thư viện mẫu.</div>`;
      return;
    }
    try {
      const list = await fn();
      turzx.templates = Array.isArray(list) ? list : [];
    } catch (_) {
      turzx.templates = [];
    }
    grid.innerHTML = "";
    if (!turzx.templates.length) {
      grid.innerHTML = `<div class="turzx-note">Chưa có mẫu dựng sẵn nào.</div>`;
      return;
    }
    turzx.templates.forEach((tpl) => {
      const card = document.createElement("button");
      card.type = "button";
      card.className = "turzx-tpl-card";
      card.innerHTML = `
        <div class="turzx-tpl-thumb">${tpl.png ? `<img src="${tpl.png}" alt="${esc(tpl.name)}" />` : `<span class="turzx-lib-thumb-ph">${tpl.orient === "portrait" ? "9:16" : "16:9"}</span>`}</div>
        <div class="turzx-tpl-name">${esc(tpl.name || tpl.id)}</div>
        <div class="turzx-tpl-orient">${tpl.orient === "portrait" ? "Dọc · 720×1280" : "Ngang · 1280×720"}</div>
      `;
      card.addEventListener("click", async () => {
        modal.classList.add("hidden");
        await turzxCreateLayout(tpl.id, tpl.name);
      });
      grid.appendChild(card);
    });
  }

  async function turzxCreateLayout(templateId = null, name = null) {
    await turzxFlushSave();
    const fn = turzxApiFn("turzx_add_layout");
    if (!fn) return;
    const res = await fn(templateId, name);
    if (res && res.ok && res.turzx) {
      state.cfg.turzx = res.turzx;
      if (res.id) turzx.editId = res.id;
      turzx.selectedId = null;
      turzx.inspTab = "layout";
      dockSetDirty("turzx-sub-main", true);
      turzxRenderAll();
      turzxFetchPreview(true);
      toast(templateId ? `Đã thêm từ mẫu "${name || templateId}".` : "Đã tạo bố cục trống.");
    } else {
      toast((res && res.error) || "Không tạo được bố cục mới.", true);
    }
  }

  function bindTurzxEvents() {
    // Refresh info
    const refBtn = $("btn-turzx-refresh-info");
    if (refBtn) refBtn.addEventListener("click", async () => {
      await turzxLoadInfo();
      toast(turzx.info && turzx.info.connected ? 'Đã kết nối màn 5.2" TURZX.' : 'Chưa phát hiện màn 5.2" TURZX.');
    });

    // Power enable/disable
    const enSw = $("sw-turzx-enabled");
    if (enSw) enSw.addEventListener("click", () => {
      if (!turzxHasCfg()) return;
      const next = state.cfg.turzx.enabled === false;
      state.cfg.turzx.enabled = next;
      turzxRenderTopbar();
      turzxQueueSave({ enabled: next }, { previewAfter: false });
    });

    // Brightness slider
    const brRng = $("rng-turzx-bright");
    if (brRng) brRng.addEventListener("input", () => {
      if (!turzxHasCfg()) return;
      const v = Number(brRng.value);
      state.cfg.turzx.brightness = v;
      const lbl = $("val-turzx-bright");
      if (lbl) lbl.textContent = `${v}%`;
      turzxQueueSave({ brightness: v }, { previewAfter: false });
    });

    // Rotate 0/90/180/270
    document.querySelectorAll("#turzx-rot-seg button").forEach((b) => {
      b.addEventListener("click", () => {
        if (!turzxHasCfg()) return;
        const r = Number(b.dataset.rot);
        state.cfg.turzx.rotate = r;
        turzxRenderTopbar();
        turzxQueueSave({ rotate: r }, { previewAfter: false });
      });
    });

    // FPS 1..10
    const fpsSel = $("sel-turzx-fps");
    if (fpsSel) fpsSel.addEventListener("change", () => {
      if (!turzxHasCfg()) return;
      const f = Number(fpsSel.value) || 2;
      state.cfg.turzx.fps = f;
      turzxQueueSave({ fps: f }, { previewAfter: false });
    });

    // Active layout select
    const actSel = $("sel-turzx-active");
    if (actSel) actSel.addEventListener("change", () => {
      if (!turzxHasCfg()) return;
      const id = actSel.value;
      if (!id) return;
      state.cfg.turzx.active = id;
      turzx.editId = id;
      turzx.selectedId = null;
      turzxRenderAll();
      turzxQueueSave({ active: id }, { previewAfter: true, immediate: true });
    });

    // Library actions
    const addTplBtn = $("btn-turzx-add-tpl");
    if (addTplBtn) addTplBtn.addEventListener("click", turzxOpenTemplatesModal);
    const addEmptyBtn = $("btn-turzx-add-empty");
    if (addEmptyBtn) addEmptyBtn.addEventListener("click", () => turzxCreateLayout(null, null));
    const emptyCreateBtn = $("btn-turzx-empty-create");
    if (emptyCreateBtn) emptyCreateBtn.addEventListener("click", () => turzxCreateLayout(null, null));

    const closeTplBtn = $("btn-close-turzx-tpl");
    const tplModal = $("turzx-tpl-modal");
    if (closeTplBtn && tplModal) {
      closeTplBtn.addEventListener("click", () => tplModal.classList.add("hidden"));
      tplModal.addEventListener("click", (e) => { if (e.target === tplModal) tplModal.classList.add("hidden"); });
    }

    // Undo / Redo buttons
    const undoBtn = $("btn-turzx-undo");
    if (undoBtn) undoBtn.addEventListener("click", turzxUndo);
    const redoBtn = $("btn-turzx-redo");
    if (redoBtn) redoBtn.addEventListener("click", turzxRedo);

    // Clicking empty canvas deselects widget and shows Layout & Background panel
    const ov = $("turzx-overlay");
    if (ov) ov.addEventListener("pointerdown", (ev) => {
      if (ev.target !== ov) return;
      if (turzx.selectedId != null || turzx.inspTab !== "layout") {
        turzx.selectedId = null;
        turzx.openSourceKey = null;
        turzx.inspTab = "layout";
        turzxRenderOverlay();
        turzxRenderInspector();
      }
    });

    // Inspector tab switch (Widget / Layout & Background)
    document.querySelectorAll("#turzx-insp-seg button").forEach((b) => {
      b.addEventListener("click", () => {
        turzx.inspTab = b.dataset.it;
        turzx.openSourceKey = null;
        turzxRenderInspector();
      });
    });

    // Apply button (in apply-dock)
    const applyBtn = $("btn-turzx-apply");
    if (applyBtn) applyBtn.addEventListener("click", async () => {
      if (!turzxHasCfg()) return;
      await turzxFlushSave();
      const fn = turzxApiFn("turzx_apply");
      if (!fn) return;
      try {
        const res = await fn();
        if (res && res.ok) {
          dockSetDirty("turzx-sub-main", false);
          turzxHomeThumb.activeId = null;
          toast('Đã áp dụng cấu hình màn 5.2" TURZX.');
        } else {
          dockSetDirty("turzx-sub-main", true);
          toast((res && res.error) || 'Lỗi áp dụng màn 5.2" TURZX.', true);
        }
      } catch (e) {
        dockSetDirty("turzx-sub-main", true);
        toast((e && e.message) || 'Lỗi áp dụng màn 5.2" TURZX.', true);
      }
    });

    // Keyboard shortcuts for WYSIWYG canvas
    document.addEventListener("keydown", (ev) => {
      if (state.view !== "turzx" || !turzxHasCfg()) return;
      const tplM = $("turzx-tpl-modal");
      if (tplM && !tplM.classList.contains("hidden")) {
        if (ev.key === "Escape") tplM.classList.add("hidden");
        return;
      }
      const tag = ev.target && ev.target.tagName ? ev.target.tagName.toUpperCase() : "";
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || (ev.target && ev.target.isContentEditable)) return;

      const mod = ev.ctrlKey || ev.metaKey;
      const k = ev.key.toLowerCase();
      if (mod && k === "z" && !ev.shiftKey) {
        ev.preventDefault();
        turzxUndo();
        return;
      }
      if ((mod && k === "y") || (mod && k === "z" && ev.shiftKey)) {
        ev.preventDefault();
        turzxRedo();
        return;
      }
      if (mod && k === "d") {
        if (turzx.selectedId) {
          ev.preventDefault();
          turzxDuplicateSelectedWidget();
        }
        return;
      }
      if (ev.key === "Delete" || ev.key === "Backspace") {
        if (turzx.selectedId) {
          ev.preventDefault();
          turzxDeleteSelectedWidget();
        }
        return;
      }

      if (["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"].includes(ev.key) && turzx.selectedId) {
        const layout = turzxCurrentLayout();
        const w = layout && (layout.widgets || []).find((x) => x.id === turzx.selectedId);
        if (!w) return;
        ev.preventDefault();
        const step = ev.shiftKey ? 10 : 1;
        const { cw, ch } = turzxCanvasDims(layout);
        turzxPushUndo(turzx.editId, layout, w.id);
        if (ev.key === "ArrowLeft") w.x -= step;
        else if (ev.key === "ArrowRight") w.x += step;
        else if (ev.key === "ArrowUp") w.y -= step;
        else if (ev.key === "ArrowDown") w.y += step;
        turzxClampWidget(w, cw, ch);
        turzxRenderOverlay();
        [["tz-geom-x", w.x], ["tz-geom-y", w.y]].forEach(([id, v]) => {
          const inp = $(id);
          if (inp) inp.value = String(v);
        });
        turzxQueueSave({ layouts: { [turzx.editId]: layout } }, { previewAfter: true });
      }
    });
  }

  // =========================================================================
  //  OTA UPDATE UI (Settings Popover + Gear Notification Dot)
  // =========================================================================
  function otaApi(name) {
    try {
      const a = api();
      return a && typeof a[name] === "function" ? a[name].bind(a) : null;
    } catch (_) {
      return null;
    }
  }

  function otaPct(progress) {
    const p = Number(progress);
    if (!isFinite(p) || p <= 0) return 0;
    const pct = p > 1 ? Math.round(p) : Math.round(p * 100);
    return Math.max(0, Math.min(100, pct));
  }

  function otaFormatCheckedAt(ts) {
    const n = Number(ts);
    if (!isFinite(n) || n <= 0) return "Chưa kiểm tra";
    const d = new Date(n * 1000);
    if (isNaN(d.getTime())) return "Chưa kiểm tra";
    const now = new Date();
    const sameDay =
      d.getFullYear() === now.getFullYear() &&
      d.getMonth() === now.getMonth() &&
      d.getDate() === now.getDate();
    const hh = String(d.getHours()).padStart(2, "0");
    const mm = String(d.getMinutes()).padStart(2, "0");
    if (sameDay) return `${hh}:${mm}`;
    const dd = String(d.getDate()).padStart(2, "0");
    const mo = String(d.getMonth() + 1).padStart(2, "0");
    return `${hh}:${mm} ${dd}/${mo}/${d.getFullYear()}`;
  }

  function otaSyncDot(st) {
    const dot = $("settings-update-dot");
    if (!dot) return;
    const show = state.updateSupported && (st === "available" || st === "ready");
    dot.classList.toggle("hidden", !show);
  }

  function otaUpdateProgressUI(progress) {
    const pct = otaPct(progress);
    const fill = $("upd-prog-fill");
    const lbl = $("upd-prog-pct");
    if (fill) fill.style.width = `${pct}%`;
    if (lbl) lbl.textContent = `${pct}%`;
  }

  function otaRender() {
    const grp = $("set-update-group");
    if (!grp) return;
    if (!state.updateSupported || !state.update) {
      grp.classList.add("hidden");
      otaSyncDot("");
      return;
    }
    grp.classList.remove("hidden");

    const info = state.update;
    const st = info.state || "idle";
    const cur = info.current || (state.meta && state.meta.app && state.meta.app.version) || "--";
    const latest = info.latest || "";

    const verEl = $("upd-version");
    if (verEl) verEl.textContent = `Phiên bản ${cur}`;

    const stEl = $("upd-status");
    if (stEl) {
      let msg = "";
      let cls = "upd-status";
      if (st === "none") {
        msg = "Đang dùng bản mới nhất";
        cls += " is-ok";
      } else if (st === "available") {
        msg = latest ? `Có bản ${latest}` : "Có bản cập nhật mới";
        cls += " is-available";
      } else if (st === "downloading") {
        msg = latest ? `Đang tải bản ${latest}…` : "Đang tải bản cập nhật…";
        cls += " is-available";
      } else if (st === "ready") {
        msg = latest ? `Có bản ${latest} · sẵn sàng cài` : "Sẵn sàng cài đặt";
        cls += " is-available";
      } else if (st === "installing") {
        msg = latest ? `Đang cài bản ${latest}…` : "Đang cài…";
        cls += " is-available";
      } else if (st === "checking") {
        msg = "Đang kiểm tra…";
      } else if (st === "error") {
        msg = info.error || "Không kiểm tra được cập nhật.";
        cls += " is-error";
      }
      stEl.className = cls + (msg ? "" : " hidden");
      stEl.textContent = msg;
    }

    const mainBtn = $("btn-upd-main");
    const dlWrap = $("upd-dl-wrap");
    const cancelBtn = $("btn-upd-cancel");
    if (st === "downloading") {
      if (mainBtn) mainBtn.classList.add("hidden");
      if (dlWrap) dlWrap.classList.remove("hidden");
      if (cancelBtn) cancelBtn.classList.toggle("hidden", !otaApi("update_cancel"));
      otaUpdateProgressUI(info.progress);
    } else {
      if (dlWrap) dlWrap.classList.add("hidden");
      if (mainBtn) {
        mainBtn.classList.remove("hidden");
        let label = "Kiểm tra cập nhật";
        let primary = false;
        let disabled = false;
        if (st === "available") {
          label = latest ? `Tải bản ${latest}` : "Tải bản mới";
          primary = true;
          disabled = !otaApi("update_download");
        } else if (st === "ready") {
          label = "Cài và khởi động lại";
          primary = true;
          disabled = !otaApi("update_install");
        } else if (st === "installing") {
          label = "Đang cài…";
          primary = true;
          disabled = true;
        } else if (st === "checking") {
          label = "Đang kiểm tra…";
          disabled = true;
        } else {
          label = "Kiểm tra cập nhật";
          disabled = !otaApi("update_check");
        }
        mainBtn.className = (primary ? "btn-garnet" : "glass-pill") + " upd-main-btn";
        mainBtn.textContent = label;
        mainBtn.disabled = disabled;
      }
    }

    const showExtra = st === "available" || st === "ready";
    const extraEl = $("upd-extra");
    const toggleBtn = $("btn-upd-notes-toggle");
    const skipBtn = $("btn-upd-skip");
    const notesEl = $("upd-notes");
    if (!showExtra) state.updateNotesOpen = false;
    if (extraEl) extraEl.classList.toggle("hidden", !showExtra);
    if (toggleBtn) {
      toggleBtn.textContent = state.updateNotesOpen ? "Ẩn thay đổi" : "Xem thay đổi";
      toggleBtn.setAttribute("aria-expanded", state.updateNotesOpen ? "true" : "false");
    }
    if (skipBtn) {
      skipBtn.classList.toggle("hidden", !(showExtra && latest && otaApi("update_skip")));
    }
    if (notesEl) {
      notesEl.classList.toggle("hidden", !(showExtra && state.updateNotesOpen));
      notesEl.textContent = (info.notes && String(info.notes).trim())
        ? String(info.notes)
        : "(Không có ghi chú phát hành)";
    }

    const autoRow = $("upd-auto-row");
    const autoSw = $("sw-upd-auto");
    const hasAuto = !!otaApi("update_set_auto");
    if (autoRow) autoRow.classList.toggle("hidden", !hasAuto);
    if (autoSw && hasAuto) setSwitch(autoSw, info.auto_check !== false);

    const chkEl = $("upd-checked");
    if (chkEl) chkEl.textContent = `Kiểm tra lần cuối: ${otaFormatCheckedAt(info.checked_at)}`;

    otaSyncDot(st);
  }

  async function otaRefreshInfo() {
    const fn = otaApi("update_info");
    if (!fn) {
      state.updateSupported = false;
      state.update = null;
      otaRender();
      return null;
    }
    try {
      const res = await fn();
      if (res && typeof res === "object") {
        state.updateSupported = true;
        state.update = res;
        otaRender();
        return res;
      }
    } catch (_) {}
    state.updateSupported = false;
    state.update = null;
    otaRender();
    return null;
  }

  function otaHandleTelemetry(u) {
    if (!otaApi("update_info")) {
      otaSyncDot("");
      return;
    }
    state.updateSupported = true;
    const prevState = state.update ? state.update.state : null;
    otaSyncDot(u.state);

    const pop = $("settings-popover");
    const popOpen = !!(pop && !pop.classList.contains("hidden"));

    if (u.state === "downloading") {
      if (state.update) {
        state.update.state = "downloading";
        state.update.progress = u.progress;
        if (u.latest) state.update.latest = u.latest;
      }
      if (popOpen) {
        if (prevState !== "downloading") otaRender();
        else otaUpdateProgressUI(u.progress);
      }
      return;
    }

    if (prevState && u.state && u.state !== prevState) {
      if (state.update) {
        state.update.state = u.state;
        if (u.latest) state.update.latest = u.latest;
      }
      if (popOpen) otaRefreshInfo();
    }
  }

  function bindOtaEvents() {
    const mainBtn = $("btn-upd-main");
    if (mainBtn) {
      mainBtn.addEventListener("click", async () => {
        const st = (state.update && state.update.state) || "idle";
        try {
          if (st === "idle" || st === "none" || st === "error") {
            const fn = otaApi("update_check");
            if (!fn) return;
            if (state.update) {
              state.update.state = "checking";
              otaRender();
            }
            const res = await fn(true);
            if (res && typeof res === "object") {
              state.update = res;
              otaRender();
            }
          } else if (st === "available") {
            const fn = otaApi("update_download");
            if (!fn) return;
            const res = await fn();
            if (res && typeof res === "object") {
              state.update = res;
              otaRender();
            }
          } else if (st === "ready") {
            const fn = otaApi("update_install");
            if (!fn) return;
            const latest = (state.update && state.update.latest) || "mới";
            const ok = await askConfirm({
              eyebrow: "CẬP NHẬT ASTRYX",
              title: "Cài và khởi động lại",
              message: `Astryx sẽ đóng (quạt về BIOS vài giây), cài bản ${latest} rồi tự mở lại. Tiếp tục?`,
              okText: "Cài và khởi động lại",
              cancelText: "Huỷ",
            });
            if (!ok) return;
            if (state.update) {
              state.update.state = "installing";
              otaRender();
            }
            const res = await fn();
            if (res && typeof res === "object") {
              state.update = res;
              otaRender();
              if (res.error) toast(res.error, true);
            }
          }
        } catch (e) {
          toast((e && e.message) || "Không thực hiện được thao tác cập nhật.", true);
          otaRefreshInfo();
        }
      });
    }

    const cancelBtn = $("btn-upd-cancel");
    if (cancelBtn) {
      cancelBtn.addEventListener("click", async () => {
        const fn = otaApi("update_cancel");
        if (!fn) return;
        try {
          const res = await fn();
          if (res && typeof res === "object") {
            state.update = res;
            otaRender();
          } else {
            otaRefreshInfo();
          }
        } catch (e) {
          toast((e && e.message) || "Không huỷ được tải cập nhật.", true);
        }
      });
    }

    const toggleBtn = $("btn-upd-notes-toggle");
    if (toggleBtn) {
      toggleBtn.addEventListener("click", () => {
        state.updateNotesOpen = !state.updateNotesOpen;
        otaRender();
      });
    }

    const skipBtn = $("btn-upd-skip");
    if (skipBtn) {
      skipBtn.addEventListener("click", async () => {
        const fn = otaApi("update_skip");
        const latest = state.update && state.update.latest;
        if (!fn || !latest) return;
        try {
          const res = await fn(latest);
          toast(`Đã bỏ qua bản ${latest}.`);
          if (res && typeof res === "object" && res.state) {
            state.update = res;
            otaRender();
          } else {
            await otaRefreshInfo();
          }
        } catch (e) {
          toast((e && e.message) || "Không bỏ qua được bản cập nhật.", true);
        }
      });
    }

    const autoSw = $("sw-upd-auto");
    if (autoSw) {
      autoSw.addEventListener("click", async () => {
        const fn = otaApi("update_set_auto");
        if (!fn) return;
        const next = autoSw.getAttribute("aria-checked") !== "true";
        setSwitch(autoSw, next);
        if (state.update) state.update.auto_check = next;
        try {
          await fn(next);
        } catch (e) {
          setSwitch(autoSw, !next);
          if (state.update) state.update.auto_check = !next;
          toast((e && e.message) || "Không lưu được cài đặt tự kiểm tra.", true);
        }
      });
    }
  }

  // =========================================================================
  //  AQUA COMPUTER (D5 NEXT + LEAKSHIELD)
  // =========================================================================
  const AQUA_ZONE_LABELS = {
    "d5:ring": "Vòng bơm",
    "d5:header": "Đầu RGBpx",
    "leak:ring": "Vòng đèn",
  };
  const AQUA_CHANNEL_LABELS = {
    pump: "Bơm",
    fan: "Cổng quạt",
  };

  const aqua = {
    loaded: false,
    loading: false,
    stopBusy: false,
    apiMissing: false,
    info: null,
    live: null,
    dragging: false,
    busy: {},
    selIdx: { pump: 0, fan: 0 },
    base: {
      pump: null,
      fan: null,
      "light:d5": null,
      "light:leak": null,
      "rgb:d5:ring": null,
      "rgb:d5:header": null,
      "rgb:leak:ring": null,
    },
    draft: {
      pump: null,
      fan: null,
      "light:d5": null,
      "light:leak": null,
      "rgb:d5:ring": null,
      "rgb:d5:header": null,
      "rgb:leak:ring": null,
    },
    pumpRaisedCount: 0,
    pumpRawCurve: null,
    lastConn: { d5: null, leak: null },
  };

  const aquaCurveObs = typeof ResizeObserver !== "undefined" ? new ResizeObserver((entries) => {
    entries.forEach((en) => {
      const box = en.target;
      const meta = box.__aquaCurve;
      if (!meta || aqua.dragging || !box.isConnected) return;
      if (Math.abs(box.clientWidth - meta.w) < 2) return;
      aquaRenderCurveSvg(box, meta.chKey);
    });
  }) : null;

  function aquaApi(name) {
    try {
      const a = api();
      return (a && typeof a[name] === "function") ? a[name].bind(a) : null;
    } catch (_) {
      return null;
    }
  }

  function aquaFin(v) {
    return v !== null && v !== undefined && v !== "" && Number.isFinite(Number(v));
  }

  function aquaFmt(v, dec = 1) {
    return aquaFin(v) ? Number(v).toFixed(dec) : "--";
  }

  function aquaInt(v) {
    return aquaFin(v) ? String(Math.round(Number(v))) : "--";
  }

  function aquaValidHex(c, fallback = "#ff0050") {
    const s = String(c || "").trim();
    return /^#[0-9a-fA-F]{6}$/.test(s) ? s.toLowerCase() : fallback;
  }

  function aquaLimits() {
    const lim = (aqua.info && aqua.info.limits) || {};
    const pumpMin = Math.max(20, aquaFin(lim.pump_min) ? Number(lim.pump_min) : 20);
    const curvePoints = Math.max(2, Math.min(32, Math.round(aquaFin(lim.curve_points) ? Number(lim.curve_points) : 16)));
    const tMin = aquaFin(lim.curve_temp_min) ? Number(lim.curve_temp_min) : 10;
    const tMaxRaw = aquaFin(lim.curve_temp_max) ? Number(lim.curve_temp_max) : 60;
    return { pumpMin, curvePoints, tMin, tMax: Math.max(tMin + 5, tMaxRaw) };
  }

  function aquaChannelBounds(chKey, chInfo) {
    const lim = aquaLimits();
    const isPump = chKey === "pump";
    const rawMin = aquaFin(chInfo && chInfo.min) ? Number(chInfo.min) : (isPump ? lim.pumpMin : 0);
    const rawMax = aquaFin(chInfo && chInfo.max) ? Number(chInfo.max) : 100;
    const floor = isPump ? Math.max(lim.pumpMin, rawMin) : Math.max(0, rawMin);
    const min = Math.min(100, floor);
    const max = Math.max(min, Math.min(100, rawMax));
    return { min, max };
  }

  function aquaLiveSource() {
    if (state.tel && state.tel.aqua && typeof state.tel.aqua === "object") return state.tel.aqua;
    if (aqua.live && typeof aqua.live === "object") return aqua.live;
    if (aqua.info && aqua.info.live && typeof aqua.info.live === "object") return aqua.info.live;
    return null;
  }

  function aquaDeviceConnected(device) {
    const live = aquaLiveSource();
    const devLive = live && live[device];
    if (devLive && typeof devLive.connected === "boolean") return devLive.connected;
    const devInfo = aqua.info && aqua.info[device];
    if (devInfo && typeof devInfo.ok === "boolean") return devInfo.ok;
    return false;
  }

  function aquaDeviceConfigurable(device) {
    const devInfo = aqua.info && aqua.info[device];
    return !!(devInfo && devInfo.ok && aquaDeviceConnected(device));
  }

  function aquaLiveCoolant() {
    const live = aquaLiveSource();
    const d5 = live && live.d5;
    if (d5 && d5.connected && aquaFin(d5.coolant)) return Number(d5.coolant);
    return null;
  }

  function aquaNormalizeCurve(rawCurve, isPump) {
    const lim = aquaLimits();
    const n = lim.curvePoints;
    const pts = [];
    let raisedLowCount = 0;

    if (Array.isArray(rawCurve) && rawCurve.length > 0) {
      for (let i = 0; i < n; i++) {
        const src = rawCurve[Math.min(i, rawCurve.length - 1)];
        const rt = Array.isArray(src) && aquaFin(src[0]) ? Number(src[0]) : (lim.tMin + ((lim.tMax - lim.tMin) * i) / Math.max(1, n - 1));
        const rp = Array.isArray(src) && aquaFin(src[1]) ? Number(src[1]) : (isPump ? lim.pumpMin : 30);
        if (isPump && rp < lim.pumpMin) raisedLowCount++;
        pts.push([
          Math.round(Math.max(lim.tMin, Math.min(lim.tMax, rt)) * 10) / 10,
          Math.round(Math.max(isPump ? lim.pumpMin : 0, Math.min(100, rp)) * 10) / 10,
        ]);
      }
    } else {
      const tStart = Math.max(lim.tMin, 25);
      const tEnd = Math.min(lim.tMax, 45);
      const pStart = isPump ? Math.max(lim.pumpMin, 30) : 30;
      for (let i = 0; i < n; i++) {
        const k = i / Math.max(1, n - 1);
        pts.push([
          Math.round((tStart + (tEnd - tStart) * k) * 10) / 10,
          Math.round(pStart + (100 - pStart) * k),
        ]);
      }
    }

    for (let i = 1; i < pts.length; i++) {
      // thiet bi can cac diem cach nhau it nhat 0,1 do
      if (pts[i][0] < pts[i - 1][0] + 0.1) pts[i][0] = Math.round((pts[i - 1][0] + 0.1) * 10) / 10;
    }
    for (let i = pts.length - 1, top = lim.tMax; i >= 0; i--, top -= 0.1) {
      if (pts[i][0] > top) pts[i][0] = Math.round(top * 10) / 10;
    }
    if (isPump) {
      for (let i = 0; i < pts.length; i++) {
        if (pts[i][1] < lim.pumpMin) pts[i][1] = lim.pumpMin;
      }
      for (let i = 1; i < pts.length; i++) {
        if (pts[i][1] < pts[i - 1][1]) pts[i][1] = pts[i - 1][1];
      }
      if (pts[pts.length - 1][1] < 60) pts[pts.length - 1][1] = 60;
    }

    return { points: pts, raisedLowCount };
  }

  function aquaCloneCurve(pts) {
    return Array.isArray(pts) ? pts.map((p) => [Number(p[0]), Number(p[1])]) : [];
  }

  function aquaCurvesEqual(a, b) {
    if (!Array.isArray(a) || !Array.isArray(b) || a.length !== b.length) return false;
    for (let i = 0; i < a.length; i++) {
      if (Math.abs(Number(a[i][0]) - Number(b[i][0])) > 0.05) return false;
      if (Math.abs(Number(a[i][1]) - Number(b[i][1])) > 0.05) return false;
    }
    return true;
  }

  function aquaEvalCurve(pts, temp) {
    if (!Array.isArray(pts) || !pts.length) return 0;
    if (temp <= pts[0][0]) return pts[0][1];
    if (temp >= pts[pts.length - 1][0]) return pts[pts.length - 1][1];
    for (let i = 0; i < pts.length - 1; i++) {
      const [t0, p0] = pts[i];
      const [t1, p1] = pts[i + 1];
      if (temp <= t1) {
        const span = t1 - t0;
        if (span <= 0.001) return p1;
        return p0 + ((temp - t0) / span) * (p1 - p0);
      }
    }
    return pts[pts.length - 1][1];
  }

  function aquaEffectsFor(device) {
    const list = (aqua.info && Array.isArray(aqua.info.effects)) ? aqua.info.effects : [];
    return list.filter((e) => e && Array.isArray(e.devices) && e.devices.includes(device));
  }

  function aquaFindEffect(device, effectId) {
    if (!effectId) return null;
    return aquaEffectsFor(device).find((e) => e.id === effectId) || null;
  }

  function aquaCloneRgb(raw) {
    const src = (raw && typeof raw === "object") ? raw : {};
    return {
      effect: src.effect != null ? String(src.effect) : null,
      effect_raw: src.effect_raw != null ? src.effect_raw : null,
      colors: Array.isArray(src.colors) ? src.colors.map((c) => aquaValidHex(c)) : [],
      params: (src.params && typeof src.params === "object") ? Object.assign({}, src.params) : {},
      flags: (src.flags && typeof src.flags === "object") ? Object.assign({}, src.flags) : {},
    };
  }

  function aquaEnsureRgbDefaults(rgb, effDef) {
    if (!effDef) return;
    const cSpec = effDef.colors || {};
    const cMin = Math.max(0, Number(cSpec.min || 0));
    const cMax = Math.max(cMin, Number(cSpec.max || 0));
    if (!Array.isArray(rgb.colors)) rgb.colors = [];
    rgb.colors = rgb.colors.slice(0, cMax).map((c, i) => aquaValidHex(c, SWATCHES[i % SWATCHES.length]));
    while (rgb.colors.length < cMin) {
      const i = rgb.colors.length;
      rgb.colors.push(aquaValidHex((cSpec.default || [])[i], SWATCHES[i % SWATCHES.length]).toLowerCase());
    }
    if (!rgb.params || typeof rgb.params !== "object") rgb.params = {};
    (effDef.params || []).forEach((p) => {
      const cur = rgb.params[p.key];
      const lo = aquaFin(p.min) ? Number(p.min) : 0;
      const hi = aquaFin(p.max) ? Number(p.max) : 100;
      const def = aquaFin(p.default) ? Number(p.default) : lo;
      rgb.params[p.key] = aquaFin(cur) ? Math.max(lo, Math.min(hi, Number(cur))) : def;
    });
    if (!rgb.flags || typeof rgb.flags !== "object") rgb.flags = {};
    (effDef.flags || []).forEach((f) => {
      if (rgb.flags[f.key] === undefined) rgb.flags[f.key] = !!f.default;
      else rgb.flags[f.key] = !!rgb.flags[f.key];
    });
  }

  function aquaRgbEqual(a, b, device) {
    if (!a || !b) return false;
    if ((a.effect ?? null) !== (b.effect ?? null)) return false;
    const effDef = aquaFindEffect(device, a.effect);
    if (!effDef) return true;
    const ca = a.colors || [];
    const cb = b.colors || [];
    if (ca.length !== cb.length) return false;
    for (let i = 0; i < ca.length; i++) {
      if (aquaValidHex(ca[i]) !== aquaValidHex(cb[i])) return false;
    }
    for (const p of (effDef.params || [])) {
      const va = aquaFin(a.params && a.params[p.key]) ? Number(a.params[p.key]) : Number(p.default ?? p.min ?? 0);
      const vb = aquaFin(b.params && b.params[p.key]) ? Number(b.params[p.key]) : Number(p.default ?? p.min ?? 0);
      if (Math.abs(va - vb) > 0.001) return false;
    }
    for (const f of (effDef.flags || [])) {
      const fa = (a.flags && a.flags[f.key] !== undefined) ? !!a.flags[f.key] : !!f.default;
      const fb = (b.flags && b.flags[f.key] !== undefined) ? !!b.flags[f.key] : !!f.default;
      if (fa !== fb) return false;
    }
    return true;
  }

  function aquaChannelDirtyState(chKey) {
    const b = aqua.base[chKey];
    const d = aqua.draft[chKey];
    if (!b || !d) return { canApply: false, canRevert: false };
    const writableMode = d.mode === "manual" || d.mode === "curve";
    let diffFromBase = false;
    if (d.mode !== b.mode) {
      diffFromBase = true;
    } else if (d.mode === "manual") {
      diffFromBase = Math.round(Number(d.pct)) !== Math.round(Number(b.pct));
    } else if (d.mode === "curve") {
      diffFromBase = !aquaCurvesEqual(d.curve, b.curve);
    }

    let diffFromRaw = diffFromBase;
    if (chKey === "pump" && d.mode === "manual" && aquaFin(b.rawPct)) {
      if (Math.round(Number(d.pct)) !== Math.round(Number(b.rawPct))) diffFromRaw = true;
    }
    if (chKey === "pump" && d.mode === "curve" && aqua.pumpRawCurve) {
      if (!aquaCurvesEqual(d.curve, aqua.pumpRawCurve)) diffFromRaw = true;
    }
    return {
      canApply: writableMode && diffFromRaw,
      canRevert: diffFromBase,
    };
  }

  function aquaIsLightDirty(device) {
    const k = `light:${device}`;
    const b = aqua.base[k];
    const d = aqua.draft[k];
    if (!b || !d) return false;
    return Math.round(Number(d.brightness)) !== Math.round(Number(b.brightness)) || !!d.on !== !!b.on;
  }

  function aquaIsRgbDirty(device, zone) {
    const k = `rgb:${device}:${zone}`;
    const b = aqua.base[k];
    const d = aqua.draft[k];
    if (!b || !d) return { canApply: false, canRevert: false };
    const changed = !aquaRgbEqual(d, b, device);
    return {
      canApply: changed && d.effect != null && !!aquaFindEffect(device, d.effect),
      canRevert: changed,
    };
  }

  function aquaBuildChannelModel(chKey, rawCh) {
    const src = (rawCh && typeof rawCh === "object") ? rawCh : {};
    const bounds = aquaChannelBounds(chKey, src);
    const mode = ["manual", "pid", "curve", "other"].includes(src.mode) ? src.mode : "other";
    const rawPct = aquaFin(src.pct) ? Number(src.pct) : bounds.min;
    const safePct = Math.round(Math.max(bounds.min, Math.min(bounds.max, rawPct)));
    const norm = aquaNormalizeCurve(src.curve, chKey === "pump");
    return {
      model: {
        mode,
        mode_raw: src.mode_raw != null ? src.mode_raw : null,
        pct: safePct,
        rawPct: Math.round(rawPct),
        min: bounds.min,
        max: bounds.max,
        curve: norm.points,
      },
      raisedLowCount: norm.raisedLowCount,
      rawCurve: Array.isArray(src.curve)
        ? src.curve.map((p) => [Number(p[0]), Number(p[1])])
        : null,
    };
  }

  function aquaSyncChannel(chKey, rawCh, forceReset) {
    const wasDirty = aquaChannelDirtyState(chKey).canRevert;
    const built = aquaBuildChannelModel(chKey, rawCh);
    aqua.base[chKey] = {
      mode: built.model.mode,
      mode_raw: built.model.mode_raw,
      pct: built.model.pct,
      rawPct: built.model.rawPct,
      min: built.model.min,
      max: built.model.max,
      curve: aquaCloneCurve(built.model.curve),
    };
    if (chKey === "pump") {
      aqua.pumpRaisedCount = built.raisedLowCount;
      aqua.pumpRawCurve = built.rawCurve;
    }
    if (forceReset || !aqua.draft[chKey] || !wasDirty) {
      aqua.draft[chKey] = {
        mode: built.model.mode,
        mode_raw: built.model.mode_raw,
        pct: built.model.pct,
        min: built.model.min,
        max: built.model.max,
        curve: aquaCloneCurve(built.model.curve),
      };
    } else {
      aqua.draft[chKey].min = built.model.min;
      aqua.draft[chKey].max = built.model.max;
    }
  }

  function aquaSyncLight(device, rawLight, forceReset) {
    const k = `light:${device}`;
    const wasDirty = aquaIsLightDirty(device);
    const src = (rawLight && typeof rawLight === "object") ? rawLight : {};
    const br = Math.max(0, Math.min(100, Math.round(aquaFin(src.brightness) ? Number(src.brightness) : 100)));
    const on = src.on !== false;
    aqua.base[k] = { brightness: br, on };
    if (forceReset || !aqua.draft[k] || !wasDirty) {
      aqua.draft[k] = { brightness: br, on };
    }
  }

  function aquaSyncRgb(device, zone, rawRgb, forceReset) {
    const k = `rgb:${device}:${zone}`;
    const wasDirty = aquaIsRgbDirty(device, zone).canRevert;
    const baseObj = aquaCloneRgb(rawRgb);
    const effDef = aquaFindEffect(device, baseObj.effect);
    if (effDef) aquaEnsureRgbDefaults(baseObj, effDef);
    aqua.base[k] = baseObj;
    if (forceReset || !aqua.draft[k] || !wasDirty) {
      const draftObj = aquaCloneRgb(baseObj);
      if (effDef) aquaEnsureRgbDefaults(draftObj, effDef);
      aqua.draft[k] = draftObj;
    }
  }

  function aquaSyncDevice(device, devObj, forceReset) {
    if (!devObj || !devObj.ok) return;
    if (device === "d5") {
      if (devObj.pump) aquaSyncChannel("pump", devObj.pump, forceReset);
      if (devObj.fan) aquaSyncChannel("fan", devObj.fan, forceReset);
      if (devObj.light) aquaSyncLight("d5", devObj.light, forceReset);
      if (devObj.rgb) {
        if (devObj.rgb.ring) aquaSyncRgb("d5", "ring", devObj.rgb.ring, forceReset);
        if (devObj.rgb.header) aquaSyncRgb("d5", "header", devObj.rgb.header, forceReset);
      }
    } else if (device === "leak") {
      if (devObj.light) aquaSyncLight("leak", devObj.light, forceReset);
      if (devObj.rgb && devObj.rgb.ring) aquaSyncRgb("leak", "ring", devObj.rgb.ring, forceReset);
    }
  }

  async function aquaLoadInfo(refresh = true, forceReset = false) {
    if (aqua.loading) return;
    const fn = aquaApi("aqua_info");
    if (!fn) {
      aqua.apiMissing = true;
      aqua.loaded = true;
      aquaRenderAll();
      return;
    }
    aqua.loading = true;
    const reloadBtn = $("btn-aqua-reload");
    if (reloadBtn) {
      reloadBtn.disabled = true;
      reloadBtn.textContent = "Đang đọc...";
    }
    try {
      const res = await fn(!!refresh);
      if (res && typeof res === "object") {
        aqua.apiMissing = false;
        aqua.info = res;
        aqua.loaded = true;
        if (res.live && typeof res.live === "object") {
          aqua.live = res.live;
        }
        if (res.d5) aquaSyncDevice("d5", res.d5, forceReset);
        if (res.leak) aquaSyncDevice("leak", res.leak, forceReset);
        if (forceReset) {
          if (res.ok === false && res.error) toast(String(res.error), true);
          else toast("Đã đọc lại cấu hình từ thiết bị.");
        }
      } else {
        aqua.loaded = true;
        if (forceReset) toast("Không nhận được dữ liệu từ thiết bị.", true);
      }
    } catch (e) {
      aqua.loaded = true;
      if (forceReset) toast((e && e.message) || "Không đọc được cấu hình Aqua Computer.", true);
    } finally {
      aqua.loading = false;
      if (reloadBtn) {
        reloadBtn.disabled = false;
        reloadBtn.textContent = "Đọc lại từ thiết bị";
      }
      if (state.view === "aqua") aquaRenderAll();
    }
  }

  function aquaEnter() {
    aquaRenderAll();
    aquaLoadInfo(true, false);
  }

  function aquaRenderHomeCard() {
    const live = aquaLiveSource();
    const d5 = live && live.d5;
    const leak = live && live.leak;
    const d5Ok = !!(d5 && d5.connected);
    const leakOk = !!(leak && leak.connected);
    const anyOk = d5Ok || leakOk;

    const dot = $("ha-dot");
    const st = $("ha-status");
    if (dot) dot.className = "dot " + (anyOk ? "dot-emerald" : "dot-muted");
    if (st) {
      if (!live) st.textContent = "Chưa có dữ liệu";
      else if (d5Ok && leakOk) st.textContent = "D5 NEXT · LEAKSHIELD";
      else if (d5Ok) st.textContent = "D5 NEXT đã kết nối";
      else if (leakOk) st.textContent = "LEAKSHIELD đã kết nối";
      else st.textContent = "Chưa kết nối";
    }

    const tEl = $("ha-temp");
    if (tEl) {
      tEl.textContent = (d5Ok && aquaFin(d5.coolant)) ? `${Number(d5.coolant).toFixed(1)}°` : "--°";
    }
    const rEl = $("ha-rpm");
    if (rEl) {
      rEl.textContent = (d5Ok && d5.pump && aquaFin(d5.pump.rpm)) ? `${Math.round(Number(d5.pump.rpm))}` : "--";
    }
    const pEl = $("ha-press");
    if (pEl) {
      pEl.textContent = (leakOk && aquaFin(leak.pressure_mbar)) ? `${Number(leak.pressure_mbar).toFixed(Math.abs(Number(leak.pressure_mbar)) < 100 ? 1 : 0)} mbar` : "--";
      pEl.classList.toggle("ha-alarm", !!(state.tel && state.tel.water && state.tel.water.alarm === "pressure"));
    }
  }

  function aquaUpdateHeroLive() {
    const live = aquaLiveSource();
    const info = aqua.info;

    // Aquasuite banner
    const asBanner = $("aqua-aquasuite-banner");
    if (asBanner) {
      asBanner.classList.toggle("hidden", !(live && live.aquasuite));
    }
    const stopBtn = $("btn-aqua-stop-suite");
    if (stopBtn) {
      const hasStopApi = !!aquaApi("aqua_stop_suite");
      stopBtn.classList.toggle("hidden", !hasStopApi);
      if (hasStopApi) {
        stopBtn.disabled = !!aqua.stopBusy;
        stopBtn.textContent = aqua.stopBusy ? "Đang tắt…" : "Tắt aquasuite";
      }
    }

    // Empty / API missing banner
    const emptyBanner = $("aqua-empty-banner");
    const emptyMsg = $("aqua-empty-msg");
    if (emptyBanner && emptyMsg) {
      const noData = aqua.apiMissing || (!live && !info);
      emptyBanner.classList.toggle("hidden", !noData);
      if (noData) emptyMsg.textContent = "Chưa có dữ liệu";
    }

    // --- D5 NEXT Hero ---
    const d5 = live && live.d5;
    const d5Info = info && info.d5;
    const d5Conn = aquaDeviceConnected("d5");
    const heroD5 = $("aqua-hero-d5");
    if (heroD5) heroD5.classList.toggle("aqua-is-offline", !d5Conn);

    const d5Dot = $("aq-d5-dot");
    const d5ConnTxt = $("aq-d5-conn");
    if (d5Dot) d5Dot.className = "dot " + (d5Conn ? "dot-emerald" : "dot-muted");
    if (d5ConnTxt) {
      d5ConnTxt.textContent = d5Conn ? "Đã kết nối" : (d5 || d5Info ? "Mất kết nối" : "Chưa có dữ liệu");
    }

    const d5Fw = $("aq-d5-fw");
    if (d5Fw) {
      d5Fw.textContent = (d5 && d5.firmware != null) ? `FW ${d5.firmware}` : "FW --";
    }

    const d5RestoreBtn = $("btn-aqua-restore-d5");
    const d5BackupVal = $("aq-d5-backup");
    const d5Backup = d5Info && d5Info.backup ? String(d5Info.backup) : null;
    if (d5RestoreBtn) {
      d5RestoreBtn.classList.toggle("hidden", !d5Backup);
      d5RestoreBtn.disabled = !d5Conn || !!aqua.busy["restore:d5"];
    }
    if (d5BackupVal) {
      d5BackupVal.textContent = d5Backup || "Chưa có";
    }

    const setT = (id, txt) => { const el = $(id); if (el) el.textContent = txt; };
    const pump = (d5 && d5.pump) || null;
    setT("aq-d5-coolant", (d5Conn && aquaFin(d5 && d5.coolant)) ? `${aquaFmt(d5.coolant, 1)}°C` : "--°C");
    setT("aq-d5-rpm", (d5Conn && pump && aquaFin(pump.rpm)) ? `${aquaInt(pump.rpm)}` : "--");
    setT("aq-d5-pct", (d5Conn && pump && aquaFin(pump.pct)) ? `${aquaFmt(pump.pct, 0)}%` : "--%");
    setT("aq-d5-watt", (d5Conn && pump && aquaFin(pump.watt)) ? `${aquaFmt(pump.watt, 2)} W` : "-- W");
    setT("aq-d5-ma", (d5Conn && pump && aquaFin(pump.ma)) ? `${aquaInt(pump.ma)} mA` : "-- mA");
    setT("aq-d5-volts", (d5Conn && d5 && (aquaFin(d5.v12) || aquaFin(d5.v5)))
      ? `${aquaFmt(d5.v12, 2)} V / ${aquaFmt(d5.v5, 2)} V`
      : "-- V / -- V");

    const fanLine = $("aq-d5-fan-line");
    if (fanLine) {
      const fan = (d5 && d5.fan) || null;
      if (!d5Conn || !fan) {
        fanLine.textContent = d5 ? "Mất kết nối" : "Chưa có dữ liệu";
        fanLine.classList.add("is-muted");
      } else if (aquaFin(fan.rpm) && aquaFin(fan.ma) && Number(fan.rpm) === 0 && Number(fan.ma) === 0) {
        fanLine.textContent = "Chưa cắm quạt";
        fanLine.classList.add("is-muted");
      } else {
        const parts = [];
        parts.push(`${aquaInt(fan.rpm)} RPM`);
        if (aquaFin(fan.pct)) parts.push(`${aquaFmt(fan.pct, 0)}%`);
        if (aquaFin(fan.watt)) parts.push(`${aquaFmt(fan.watt, 1)} W`);
        if (aquaFin(fan.ma)) parts.push(`${aquaInt(fan.ma)} mA`);
        fanLine.textContent = parts.join(" · ");
        fanLine.classList.remove("is-muted");
      }
    }

    const d5ErrEl = $("aq-d5-err");
    if (d5ErrEl) {
      const errMsg = d5Info && !d5Info.ok && d5Info.error ? String(d5Info.error) : "";
      d5ErrEl.classList.toggle("hidden", !errMsg);
      d5ErrEl.textContent = errMsg;
    }

    // --- LEAKSHIELD Hero ---
    const leak = live && live.leak;
    const leakInfo = info && info.leak;
    const leakConn = aquaDeviceConnected("leak");
    const heroLeak = $("aqua-hero-leak");
    if (heroLeak) heroLeak.classList.toggle("aqua-is-offline", !leakConn);

    const leakDot = $("aq-leak-dot");
    const leakConnTxt = $("aq-leak-conn");
    if (leakDot) leakDot.className = "dot " + (leakConn ? "dot-emerald" : "dot-muted");
    if (leakConnTxt) {
      leakConnTxt.textContent = leakConn ? "Đã kết nối" : (leak || leakInfo ? "Mất kết nối" : "Chưa có dữ liệu");
    }

    const leakRestoreBtn = $("btn-aqua-restore-leak");
    const leakBackup = leakInfo && leakInfo.backup ? String(leakInfo.backup) : null;
    if (leakRestoreBtn) {
      leakRestoreBtn.classList.toggle("hidden", !leakBackup);
      leakRestoreBtn.disabled = !leakConn || !!aqua.busy["restore:leak"];
    }

    setT("aq-leak-press", (leakConn && leak && aquaFin(leak.pressure_mbar)) ? aquaFmt(leak.pressure_mbar, 1) : "--");
    const aqPressEl = $("aq-leak-press");
    const aqPressBox = aqPressEl && aqPressEl.closest(".aqua-pressure-val");
    if (aqPressBox) {
      aqPressBox.classList.toggle("is-alarm", !!(state.tel && state.tel.water && state.tel.water.alarm === "pressure"));
    }

    // Dong bo hang canh bao ap suat (luu o Astryx, chinh duoc ca khi mat ket noi)
    const aqAlarmRow = $("aqua-leak-alarm-row");
    if (aqAlarmRow) {
      const hasWater = waterHasCfg();
      aqAlarmRow.classList.toggle("hidden", !hasWater);
      if (hasWater) {
        const wc = state.cfg.water;
        const pOn = wc.alarm_pressure_mbar != null;
        if (pOn && Number.isFinite(Number(wc.alarm_pressure_mbar))) {
          water.lastPressureThr = Number(wc.alarm_pressure_mbar);
        }
        const pSw = $("sw-aqua-alarm-pressure");
        const pInp = $("inp-aqua-alarm-pressure");
        setSwitch(pSw, pOn);
        if (pInp) {
          pInp.disabled = !pOn;
          if (document.activeElement !== pInp) {
            pInp.value = String(pOn ? wc.alarm_pressure_mbar : water.lastPressureThr);
          }
        }
      }
    }
    setT("aq-leak-pmin", (leakConn && leak && aquaFin(leak.pressure_min)) ? `${aquaFmt(leak.pressure_min, 1)} mbar` : "-- mbar");
    setT("aq-leak-ptgt", (leakConn && leak && aquaFin(leak.pressure_target)) ? `${aquaFmt(leak.pressure_target, 1)} mbar` : "-- mbar");
    setT("aq-leak-pmax", (leakConn && leak && aquaFin(leak.pressure_max)) ? `${aquaFmt(leak.pressure_max, 1)} mbar` : "-- mbar");

    let tempStr = "-- °C";
    if (leakConn && leak) {
      const hasT1 = aquaFin(leak.temp1);
      const hasT2 = aquaFin(leak.temp2) && Number(leak.temp2) > 0.5; // ~0 do = khong gan cam bien
      if (hasT1 && hasT2) tempStr = `${aquaFmt(leak.temp1, 1)} / ${aquaFmt(leak.temp2, 1)} °C`;
      else if (hasT1) tempStr = `${aquaFmt(leak.temp1, 1)} °C`;
      else if (hasT2) tempStr = `${aquaFmt(leak.temp2, 1)} °C`;
    }
    setT("aq-leak-temp", tempStr);
    setT("aq-leak-res", (leakConn && leak && aquaFin(leak.reservoir_ml)) ? `${aquaInt(leak.reservoir_ml)} ml` : "-- ml");
    setT("aq-leak-fill", (leakConn && leak && aquaFin(leak.filled_ml)) ? `${aquaInt(leak.filled_ml)} ml` : "-- ml");

    const atmoNote = $("aq-leak-atmo-note");
    if (atmoNote) {
      const showAtmo = !!(
        leakConn && leak &&
        aquaFin(leak.pressure_target) && aquaFin(leak.pressure_mbar) &&
        Number(leak.pressure_target) === 0 && Math.abs(Number(leak.pressure_mbar)) < 5
      );
      atmoNote.classList.toggle("hidden", !showAtmo);
    }

    const leakErrEl = $("aq-leak-err");
    if (leakErrEl) {
      const errMsg = leakInfo && !leakInfo.ok && leakInfo.error ? String(leakInfo.error) : "";
      leakErrEl.classList.toggle("hidden", !errMsg);
      leakErrEl.textContent = errMsg;
    }

    // Update control card offline classes if connectivity flipped (without deleting drafts!)
    aquaSyncOfflineLock("d5", d5Conn);
    aquaSyncOfflineLock("leak", leakConn);
  }

  function aquaSyncOfflineLock(device, connected) {
    const cards = device === "d5"
      ? [$("aqua-ch-pump"), $("aqua-ch-fan"), $("aqua-light-d5")]
      : [$("aqua-light-leak")];
    cards.forEach((c) => {
      if (!c) return;
      c.classList.toggle("aqua-is-offline", !connected);
      c.querySelectorAll("input, select, button").forEach((el) => {
        if (el.hasAttribute("data-aqua-apply") || el.hasAttribute("data-aqua-revert")) return;
        el.disabled = !connected;
      });
    });
    if (aqua.lastConn[device] !== null && aqua.lastConn[device] !== connected) {
      aqua.lastConn[device] = connected;
      if (device === "d5") {
        aquaUpdateBlockButtons("pump");
        aquaUpdateBlockButtons("fan");
        aquaUpdateBlockButtons("light:d5");
        aquaUpdateBlockButtons("rgb:d5:ring");
        aquaUpdateBlockButtons("rgb:d5:header");
      } else {
        aquaUpdateBlockButtons("light:leak");
        aquaUpdateBlockButtons("rgb:leak:ring");
      }
    } else {
      aqua.lastConn[device] = connected;
    }
  }

  function aquaApplyTelemetry(tel) {
    if (tel && tel.aqua && typeof tel.aqua === "object") {
      aqua.live = tel.aqua;
    }
    aquaRenderHomeCard();
    if (state.view !== "aqua") return;
    aquaUpdateHeroLive();

    // Update live coolant marker on visible 16-pt curves without touching handles or drafts
    if (!aqua.dragging) {
      ["pump", "fan"].forEach((chKey) => {
        const box = document.getElementById(`aqua-curve-box-${chKey}`);
        if (box && box.__aquaCurve) {
          aquaUpdateCurveLiveMarker(box, chKey);
        }
      });
    }
  }

  function aquaRenderAll() {
    aquaRenderHomeCard();
    if (state.view !== "aqua") return;
    aquaRenderChannel("pump");
    aquaRenderChannel("fan");
    aquaRenderLightBar("d5");
    aquaRenderRgbZone("d5", "ring");
    aquaRenderRgbZone("d5", "header");
    aquaRenderLightBar("leak");
    aquaRenderRgbZone("leak", "ring");
    aquaUpdateHeroLive();
  }

  function aquaUpdateBlockButtons(blockKey) {
    const applyBtn = document.querySelector(`[data-aqua-apply="${blockKey}"]`);
    const revertBtn = document.querySelector(`[data-aqua-revert="${blockKey}"]`);
    const statusEl = document.querySelector(`[data-aqua-status="${blockKey}"]`);
    const busy = !!aqua.busy[blockKey];

    let device = "d5";
    let canApply = false;
    let canRevert = false;

    if (blockKey === "pump" || blockKey === "fan") {
      device = "d5";
      const st = aquaChannelDirtyState(blockKey);
      canApply = st.canApply;
      canRevert = st.canRevert;
    } else if (blockKey === "light:d5" || blockKey === "light:leak") {
      device = blockKey.split(":")[1];
      const dirty = aquaIsLightDirty(device);
      canApply = dirty;
      canRevert = dirty;
    } else if (blockKey.startsWith("rgb:")) {
      const parts = blockKey.split(":");
      device = parts[1];
      const st = aquaIsRgbDirty(device, parts[2]);
      canApply = st.canApply;
      canRevert = st.canRevert;
    }

    const okDev = aquaDeviceConfigurable(device) && !aqua.busy[`restore:${device}`];
    if (applyBtn) {
      applyBtn.disabled = busy || !okDev || !canApply;
      applyBtn.textContent = busy ? "Đang ghi..." : "Áp dụng";
    }
    if (revertBtn) {
      revertBtn.disabled = busy || !okDev || !canRevert;
    }
    if (statusEl) {
      const dirty = canApply || canRevert;
      statusEl.classList.toggle("is-dirty", dirty);
      const lbl = statusEl.querySelector("span");
      if (lbl) {
        if (busy) lbl.textContent = "Đang ghi vào thiết bị...";
        else if (!aquaDeviceConnected(device)) lbl.textContent = "Thiết bị mất kết nối";
        else if (dirty) lbl.textContent = "Có thay đổi chưa áp dụng";
        else lbl.textContent = "Khớp với thiết bị";
      }
    }
  }

  function aquaBuildFooter(blockKey, onRevert, onApply) {
    const foot = document.createElement("div");
    foot.className = "aqua-block-foot";

    const status = document.createElement("span");
    status.className = "aqua-dirty-status";
    status.dataset.aquaStatus = blockKey;
    const dot = document.createElement("i");
    const txt = document.createElement("span");
    txt.textContent = "Khớp với thiết bị";
    status.append(dot, txt);

    const btns = document.createElement("div");
    btns.className = "aqua-block-btns";

    const revBtn = document.createElement("button");
    revBtn.type = "button";
    revBtn.className = "glass-pill pill-sm";
    revBtn.dataset.aquaRevert = blockKey;
    revBtn.textContent = "Hoàn tác";
    revBtn.addEventListener("click", onRevert);

    const appBtn = document.createElement("button");
    appBtn.type = "button";
    appBtn.className = "btn-garnet";
    appBtn.dataset.aquaApply = blockKey;
    appBtn.textContent = "Áp dụng";
    appBtn.addEventListener("click", onApply);

    btns.append(revBtn, appBtn);
    foot.append(status, btns);
    return foot;
  }

  function aquaModeDisplayName(mode, modeRaw) {
    if (mode === "manual") return "Cố định";
    if (mode === "curve") return "Theo nhiệt nước";
    if (mode === "pid") return "PID";
    return modeRaw != null ? `Chế độ khác (#${modeRaw})` : "Chế độ khác";
  }

  function aquaFormatChannelSummary(chObj) {
    if (!chObj) return "không xác định";
    if (chObj.mode === "manual") return `Cố định ${Math.round(Number(chObj.pct))}%`;
    if (chObj.mode === "curve") {
      const pts = Array.isArray(chObj.curve) ? chObj.curve : [];
      if (!pts.length) return "Theo nhiệt nước";
      const pcts = pts.map((p) => Number(p[1]));
      const mn = Math.round(Math.min(...pcts));
      const mx = Math.round(Math.max(...pcts));
      return `Theo nhiệt nước (${mn}% – ${mx}%, ${pts.length} điểm)`;
    }
    return `${aquaModeDisplayName(chObj.mode, chObj.mode_raw)} (đặt từ aquasuite)`;
  }

  // -------------------- D5 NEXT Channel Rendering & Curve --------------------
  function aquaRenderChannel(chKey) {
    const card = $(chKey === "pump" ? "aqua-ch-pump" : "aqua-ch-fan");
    if (!card) return;
    card.innerHTML = "";
    const d5Conn = aquaDeviceConnected("d5");
    card.classList.toggle("aqua-is-offline", !d5Conn);

    const head = document.createElement("div");
    head.className = "aqua-card-head";
    const titleWrap = document.createElement("div");
    const micro = document.createElement("div");
    micro.className = "micro-label";
    micro.textContent = chKey === "pump" ? "D5 NEXT · KÊNH BƠM" : "D5 NEXT · KÊNH QUẠT";
    const h3 = document.createElement("h3");
    h3.textContent = AQUA_CHANNEL_LABELS[chKey] || chKey;
    titleWrap.append(micro, h3);
    head.appendChild(titleWrap);

    const draft = aqua.draft[chKey];
    const base = aqua.base[chKey];
    const d5Info = aqua.info && aqua.info.d5;

    if (!draft || !d5Info || !d5Info.ok) {
      card.appendChild(head);
      const empty = document.createElement("div");
      empty.className = "aqua-empty-state";
      empty.textContent = (d5Info && !d5Info.ok && d5Info.error) ? String(d5Info.error) : "Chưa có dữ liệu";
      card.appendChild(empty);
      return;
    }

    const isExtMode = draft.mode === "pid" || draft.mode === "other";
    if (isExtMode) {
      const badge = document.createElement("span");
      badge.className = "aqua-mode-badge";
      badge.textContent = `${aquaModeDisplayName(draft.mode, draft.mode_raw)} · đặt từ aquasuite`;
      head.appendChild(badge);
    }
    card.appendChild(head);

    const body = document.createElement("div");
    body.className = "aqua-ctrl-body";

    // Mode selector row
    const modeRow = document.createElement("div");
    modeRow.className = "aqua-mode-row";
    const seg = document.createElement("div");
    seg.className = "seg-trough seg-compact";
    [
      { id: "manual", label: "Cố định" },
      { id: "curve", label: "Theo nhiệt nước" },
    ].forEach((opt) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.textContent = opt.label;
      if (draft.mode === opt.id) btn.classList.add("active");
      btn.addEventListener("click", () => {
        if (draft.mode === opt.id) return;
        draft.mode = opt.id;
        aquaRenderChannel(chKey);
      });
      seg.appendChild(btn);
    });
    modeRow.appendChild(seg);

    const limHint = document.createElement("span");
    limHint.className = "aqua-limits-hint";
    limHint.textContent = chKey === "pump"
      ? `Giới hạn: ${Math.round(draft.min)}% – ${Math.round(draft.max)}%`
      : `Phạm vi: ${Math.round(draft.min)}% – ${Math.round(draft.max)}%`;
    modeRow.appendChild(limHint);
    body.appendChild(modeRow);

    if (isExtMode) {
      const extBox = document.createElement("div");
      extBox.className = "aqua-ext-mode-box";
      const st = document.createElement("strong");
      st.textContent = aquaModeDisplayName(draft.mode, draft.mode_raw);
      const sp = document.createElement("span");
      sp.textContent = " (đặt từ aquasuite). Bạn có thể chọn \"Cố định\" hoặc \"Theo nhiệt nước\" ở trên rồi bấm Áp dụng để chuyển chế độ.";
      extBox.append(st, sp);
      body.appendChild(extBox);
    } else if (draft.mode === "manual") {
      const wrap = document.createElement("div");
      wrap.className = "leica-slider-wrap";
      wrap.style.padding = "10px 0 4px";

      const lbl = document.createElement("span");
      lbl.className = "micro-label";
      lbl.textContent = "TỐC ĐỘ";

      const track = document.createElement("div");
      track.className = "leica-track";
      const rng = document.createElement("input");
      rng.type = "range";
      rng.min = String(Math.round(draft.min));
      rng.max = String(Math.round(draft.max));
      rng.step = "1";
      rng.value = String(Math.max(Math.round(draft.min), Math.min(Math.round(draft.max), Math.round(draft.pct))));
      rng.setAttribute("aria-label", chKey === "pump" ? "Tốc độ bơm cố định (%)" : "Tốc độ cổng quạt cố định (%)");
      const ticks = document.createElement("div");
      ticks.className = "leica-ticks";
      ticks.setAttribute("aria-hidden", "true");
      track.append(rng, ticks);

      const readout = document.createElement("span");
      readout.className = "slider-readout";
      readout.textContent = `${rng.value}%`;

      rng.addEventListener("input", () => {
        draft.pct = Number(rng.value);
        readout.textContent = `${draft.pct}%`;
        aquaUpdateBlockButtons(chKey);
      });

      wrap.append(lbl, track, readout);
      body.appendChild(wrap);
    } else if (draft.mode === "curve") {
      const cWrap = document.createElement("div");
      cWrap.className = "aqua-curve-wrap";

      if (chKey === "pump" && aqua.pumpRaisedCount > 0) {
        const note = document.createElement("div");
        note.className = "aqua-raised-note";
        const lim = aquaLimits();
        note.textContent = `Đường cong đọc từ thiết bị có ${aqua.pumpRaisedCount} điểm dưới ${Math.round(lim.pumpMin)}%; bản nháp đã được nâng lên tối thiểu ${Math.round(lim.pumpMin)}% (điểm cuối ≥ 60%, không giảm).`;
        cWrap.appendChild(note);
      }

      const stage = document.createElement("div");
      stage.className = "curve-stage aqua-curve-stage";
      stage.id = `aqua-curve-box-${chKey}`;
      cWrap.appendChild(stage);

      const ptBar = document.createElement("div");
      ptBar.className = "aqua-curve-pointbar";

      const nav = document.createElement("div");
      nav.className = "aqua-pt-nav";
      const prevBtn = document.createElement("button");
      prevBtn.type = "button";
      prevBtn.className = "aqua-icon-btn";
      prevBtn.textContent = "‹";
      prevBtn.setAttribute("aria-label", "Chọn điểm trước trên đường cong");

      const readout = document.createElement("span");
      readout.className = "aqua-pt-readout";
      readout.id = `aqua-pt-readout-${chKey}`;

      const nextBtn = document.createElement("button");
      nextBtn.type = "button";
      nextBtn.className = "aqua-icon-btn";
      nextBtn.textContent = "›";
      nextBtn.setAttribute("aria-label", "Chọn điểm kế tiếp trên đường cong");

      prevBtn.addEventListener("click", () => {
        const n = (draft.curve && draft.curve.length) || 16;
        aqua.selIdx[chKey] = (aqua.selIdx[chKey] - 1 + n) % n;
        aquaRenderCurveSvg(stage, chKey);
      });
      nextBtn.addEventListener("click", () => {
        const n = (draft.curve && draft.curve.length) || 16;
        aqua.selIdx[chKey] = (aqua.selIdx[chKey] + 1) % n;
        aquaRenderCurveSvg(stage, chKey);
      });

      nav.append(prevBtn, readout, nextBtn);

      const hint = document.createElement("span");
      hint.className = "aqua-pt-hint";
      hint.textContent = chKey === "pump"
        ? "Kéo điểm để chỉnh · ≥ 20%, điểm cuối ≥ 60%, không giảm"
        : "Kéo từng điểm trực tiếp trên đồ thị (16 điểm)";

      ptBar.append(nav, hint);
      cWrap.appendChild(ptBar);
      body.appendChild(cWrap);

      requestAnimationFrame(() => {
        if (stage.isConnected) aquaRenderCurveSvg(stage, chKey);
      });
    }

    card.appendChild(body);

    // Footer: Hoàn tác + Áp dụng
    const foot = aquaBuildFooter(
      chKey,
      () => {
        if (!base) return;
        aqua.draft[chKey] = {
          mode: base.mode,
          mode_raw: base.mode_raw,
          pct: base.pct,
          min: base.min,
          max: base.max,
          curve: aquaCloneCurve(base.curve),
        };
        aquaRenderChannel(chKey);
      },
      () => aquaApplyChannel(chKey)
    );
    card.appendChild(foot);
    aquaUpdateBlockButtons(chKey);
  }

  function aquaCurveGeom(box) {
    const W = Math.max(320, Math.round(box.clientWidth || 540));
    const H = Math.max(160, Math.round(box.clientHeight || 236));
    const lim = aquaLimits();
    const padL = 42, padR = 20, padT = 32, padB = 28;
    const cw = W - padL - padR;
    const ch = H - padT - padB;
    const xOf = (t) => padL + ((Math.max(lim.tMin, Math.min(lim.tMax, t)) - lim.tMin) / (lim.tMax - lim.tMin)) * cw;
    const yOf = (p) => padT + (1 - Math.max(0, Math.min(100, p)) / 100) * ch;
    const tOf = (x) => lim.tMin + ((x - padL) / cw) * (lim.tMax - lim.tMin);
    const pOf = (y) => (1 - (y - padT) / ch) * 100;
    return { W, H, lim, padL, padR, padT, padB, cw, ch, xOf, yOf, tOf, pOf };
  }

  function aquaLiveMarkerSvg(g, pts) {
    const liveT = aquaLiveCoolant();
    if (liveT == null || !pts || !pts.length) return "";
    const ct = Math.max(g.lim.tMin, Math.min(g.lim.tMax, liveT));
    const cp = Math.round(aquaEvalCurve(pts, ct));
    const lx = g.xOf(ct);
    const ly = g.yOf(cp);
    const pillHalf = 54;
    const pillX = Math.max(g.padL + pillHalf + 2, Math.min(g.W - g.padR - pillHalf - 2, lx));
    const tail = Math.max(-(pillHalf - 12), Math.min(pillHalf - 12, lx - pillX));
    return `
      <line x1="${lx.toFixed(1)}" y1="${g.padT - 4}" x2="${lx.toFixed(1)}" y2="${g.padT + g.ch}" stroke="var(--emerald)" stroke-width="1.4" stroke-dasharray="3 3" opacity="0.8"/>
      <circle cx="${lx.toFixed(1)}" cy="${ly.toFixed(1)}" r="4.8" fill="var(--emerald)" stroke="var(--bg-base)" stroke-width="2"/>
      <g class="live-chip" transform="translate(${pillX.toFixed(1)}, 14)">
        <rect x="${-pillHalf}" y="-10.5" width="${pillHalf * 2}" height="21" rx="10.5"/>
        <path class="lc-tail" d="M ${(tail - 4).toFixed(1)} 10 L ${tail.toFixed(1)} 14.5 L ${(tail + 4).toFixed(1)} 10 Z"/>
        <circle cx="${-(pillHalf - 11)}" cy="0" r="3" fill="var(--emerald)"/>
        <text class="lc-temp" x="${-(pillHalf - 19)}" y="3.8">${liveT.toFixed(1)}°C</text>
        <path class="lc-arrow" d="M 6 -3 L 9.5 0 L 6 3"/>
        <text class="lc-pct" x="${pillHalf - 8}" y="4" text-anchor="end">${cp}%</text>
      </g>
    `;
  }

  function aquaUpdateCurveLiveMarker(box, chKey) {
    const draft = aqua.draft[chKey];
    if (!draft || draft.mode !== "curve") return;
    const liveG = box.querySelector(".aqua-live-marker");
    if (!liveG) return;
    const g = aquaCurveGeom(box);
    liveG.innerHTML = aquaLiveMarkerSvg(g, draft.curve);
  }

  function aquaUpdatePointReadout(chKey) {
    const draft = aqua.draft[chKey];
    const el = $(`aqua-pt-readout-${chKey}`);
    if (!el || !draft || !Array.isArray(draft.curve) || !draft.curve.length) return;
    const idx = Math.max(0, Math.min(draft.curve.length - 1, aqua.selIdx[chKey] || 0));
    const [t, p] = draft.curve[idx];
    el.textContent = `Điểm #${idx + 1}/${draft.curve.length} · ${Number(t).toFixed(1)}°C → ${Math.round(Number(p))}%`;
  }

  function aquaRenderCurveSvg(box, chKey) {
    const draft = aqua.draft[chKey];
    if (!box || !draft || !Array.isArray(draft.curve) || !draft.curve.length) return;
    const isPump = chKey === "pump";
    const g = aquaCurveGeom(box);
    box.__aquaCurve = { chKey, w: g.W, h: g.H };
    if (aquaCurveObs && !box.__aquaObserved) {
      aquaCurveObs.observe(box);
      box.__aquaObserved = true;
    }

    const pts = draft.curve;
    const n = pts.length;
    const selIdx = Math.max(0, Math.min(n - 1, aqua.selIdx[chKey] || 0));
    aqua.selIdx[chKey] = selIdx;
    aquaUpdatePointReadout(chKey);

    const buildInner = () => {
      const ext = [[g.lim.tMin, pts[0][1]], ...pts, [g.lim.tMax, pts[n - 1][1]]];
      const coords = ext.map(([t, p]) => [g.xOf(t), g.yOf(p)]);
      const lineD = coords.map((pt, i) => `${i === 0 ? "M" : "L"} ${pt[0].toFixed(1)} ${pt[1].toFixed(1)}`).join(" ");
      const areaD = `${lineD} L ${g.xOf(g.lim.tMax).toFixed(1)} ${(g.padT + g.ch).toFixed(1)} L ${g.xOf(g.lim.tMin).toFixed(1)} ${(g.padT + g.ch).toFixed(1)} Z`;
      const gid = `aq-cg-${chKey}`;

      let gridHtml = "";
      [0, 25, 50, 75, 100].forEach((p) => {
        const y = g.yOf(p);
        gridHtml += `<line x1="${g.padL}" y1="${y.toFixed(1)}" x2="${g.W - g.padR}" y2="${y.toFixed(1)}" stroke="var(--curve-grid)" stroke-width="1"/>`;
        gridHtml += `<text x="${g.padL - 7}" y="${(y + 4).toFixed(1)}" text-anchor="end" fill="var(--text-muted)" font-size="10.5">${p}%</text>`;
      });
      const stepT = (g.lim.tMax - g.lim.tMin) <= 30 ? 5 : 10;
      for (let t = g.lim.tMin; t <= g.lim.tMax + 0.01; t += stepT) {
        const x = g.xOf(t);
        gridHtml += `<line x1="${x.toFixed(1)}" y1="${g.padT}" x2="${x.toFixed(1)}" y2="${g.padT + g.ch}" stroke="var(--curve-grid)" stroke-width="1"/>`;
        gridHtml += `<text x="${x.toFixed(1)}" y="${g.H - 8}" text-anchor="middle" fill="var(--text-muted)" font-size="10.5">${Math.round(t)}°C</text>`;
      }

      let safetyHtml = "";
      if (isPump) {
        const yMin = g.yOf(g.lim.pumpMin);
        const y60 = g.yOf(60);
        safetyHtml = `
          <rect x="${g.padL}" y="${yMin.toFixed(1)}" width="${g.cw}" height="${(g.padT + g.ch - yMin).toFixed(1)}" fill="var(--danger)" opacity="0.08"/>
          <line x1="${g.padL}" y1="${yMin.toFixed(1)}" x2="${g.W - g.padR}" y2="${yMin.toFixed(1)}" stroke="var(--danger)" stroke-width="1" stroke-dasharray="4 3" opacity="0.65"/>
          <text x="${g.padL + 6}" y="${(yMin - 4).toFixed(1)}" fill="var(--danger)" font-size="9.5" opacity="0.85">Tối thiểu ${Math.round(g.lim.pumpMin)}%</text>
          <line x1="${(g.W - g.padR - 26).toFixed(1)}" y1="${y60.toFixed(1)}" x2="${g.W - g.padR}" y2="${y60.toFixed(1)}" stroke="var(--accent-2)" stroke-width="1.2" stroke-dasharray="3 2" opacity="0.75"/>
        `;
      }

      const curSel = aqua.selIdx[chKey] || 0;
      let nodesHtml = "";
      pts.forEach(([t, p], i) => {
        const cx = g.xOf(t);
        const cy = g.yOf(p);
        const isSel = i === curSel;
        const showLbl = isSel || i === 0 || i === n - 1;
        const lblY = cy < g.padT + 20 ? cy + 18 : cy - 11;
        nodesHtml += `
          <g class="curve-node" data-idx="${i}">
            ${showLbl ? `<text x="${cx.toFixed(1)}" y="${lblY.toFixed(1)}" text-anchor="middle" fill="${isSel ? "var(--text-primary)" : "var(--text-secondary)"}" font-size="${isSel ? "12" : "10"}" font-weight="${isSel ? "700" : "600"}">${Math.round(p)}%</text>` : ""}
            ${isSel ? `<circle cx="${cx.toFixed(1)}" cy="${cy.toFixed(1)}" r="10" fill="var(--curve-stroke)" fill-opacity="0.22"/>` : ""}
            <circle cx="${cx.toFixed(1)}" cy="${cy.toFixed(1)}" r="${isSel ? 6.5 : 4.6}" fill="var(--bg-base)" stroke="var(--curve-stroke)" stroke-width="${isSel ? 2.6 : 2}" class="curve-handle" data-idx="${i}"/>
            <circle cx="${cx.toFixed(1)}" cy="${cy.toFixed(1)}" r="12" fill="transparent" class="curve-handle" data-idx="${i}"/>
          </g>
        `;
      });

      return `
        <defs>
          <linearGradient id="${gid}" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stop-color="var(--curve-stroke)" stop-opacity="0.28"/>
            <stop offset="100%" stop-color="var(--curve-stroke)" stop-opacity="0.01"/>
          </linearGradient>
        </defs>
        ${gridHtml}
        ${safetyHtml}
        <path d="${areaD}" fill="url(#${gid})"/>
        <path d="${lineD}" fill="none" stroke="var(--curve-stroke)" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"/>
        <g class="aqua-live-marker">${aquaLiveMarkerSvg(g, pts)}</g>
        ${nodesHtml}
      `;
    };

    box.innerHTML = `<svg class="curve-svg" viewBox="0 0 ${g.W} ${g.H}">${buildInner()}</svg>`;
    const svg = box.querySelector("svg");
    if (!svg) return;

    svg.addEventListener("pointerdown", (ev) => {
      const target = ev.target && ev.target.closest ? ev.target.closest(".curve-handle") : null;
      if (!target) return;
      if (!aquaDeviceConfigurable("d5") || aqua.busy[chKey] || aqua.busy["restore:d5"]) return;
      ev.preventDefault();
      const idx = Number(target.dataset.idx);
      aqua.selIdx[chKey] = idx;
      aqua.dragging = true;
      state.activeDrag = true;
      svg.setPointerCapture(ev.pointerId);

      const move = (e) => {
        const rect = svg.getBoundingClientRect();
        const sx = ((e.clientX - rect.left) / rect.width) * g.W;
        const sy = ((e.clientY - rect.top) / rect.height) * g.H;
        const prevT = idx === 0 ? g.lim.tMin : pts[idx - 1][0] + 0.1;
        const nextT = idx === n - 1 ? g.lim.tMax : pts[idx + 1][0] - 0.1;
        const rawT = Math.round(g.tOf(sx) * 2) / 2;
        const nt = Math.round(Math.max(prevT, Math.min(nextT, rawT)) * 10) / 10;
        const minP = isPump ? (idx === n - 1 ? 60 : g.lim.pumpMin) : 0;
        const np = Math.max(minP, Math.min(100, Math.round(g.pOf(sy))));
        pts[idx] = [nt, np];

        if (isPump) {
          for (let j = idx + 1; j < n; j++) {
            if (pts[j][1] < np) pts[j][1] = np;
          }
          for (let j = idx - 1; j >= 0; j--) {
            if (pts[j][1] > np) pts[j][1] = Math.max(g.lim.pumpMin, np);
          }
          if (pts[n - 1][1] < 60) pts[n - 1][1] = 60;
        }
        svg.innerHTML = buildInner();
        aquaUpdatePointReadout(chKey);
        aquaUpdateBlockButtons(chKey);
      };

      const up = () => {
        aqua.dragging = false;
        state.activeDrag = false;
        svg.removeEventListener("pointermove", move);
        svg.removeEventListener("pointerup", up);
        svg.removeEventListener("pointercancel", up);
        aquaRenderCurveSvg(box, chKey);
        aquaUpdateBlockButtons(chKey);
      };

      svg.innerHTML = buildInner();
      aquaUpdatePointReadout(chKey);
      svg.addEventListener("pointermove", move);
      svg.addEventListener("pointerup", up);
      svg.addEventListener("pointercancel", up);
    });
  }

  async function aquaApplyChannel(chKey) {
    const draft = aqua.draft[chKey];
    const base = aqua.base[chKey];
    if (!draft || !aquaDeviceConfigurable("d5")) return;
    if (draft.mode !== "manual" && draft.mode !== "curve") return;

    const fn = aquaApi("aqua_set_channel");
    if (!fn) {
      toast("Chưa có dữ liệu (API chưa sẵn sàng).", true);
      return;
    }

    if (chKey === "pump") {
      const fromSrc = base && base.mode === "curve" && aqua.pumpRawCurve
        ? Object.assign({}, base, { curve: aqua.pumpRawCurve })
        : (base && base.mode === "manual" && aquaFin(base.rawPct)
          ? Object.assign({}, base, { pct: base.rawPct })
          : base);
      const fromTxt = aquaFormatChannelSummary(fromSrc);
      const toTxt = aquaFormatChannelSummary(draft);
      const ok = await askConfirm({
        eyebrow: "BƠM D5 NEXT",
        title: "Xác nhận áp dụng cho bơm",
        message: `Thay đổi bơm D5 NEXT từ ${fromTxt} sang ${toTxt}? Cấu hình sẽ được ghi trực tiếp vào thiết bị.`,
        okText: "Áp dụng cho bơm",
        cancelText: "Huỷ",
      });
      if (!ok) return;
    }

    const patch = draft.mode === "manual"
      ? { mode: "manual", pct: Number(draft.pct) }
      : { mode: "curve", curve: draft.curve.map(([t, p]) => [Number(t), Number(p)]) };

    aqua.busy[chKey] = true;
    aquaUpdateBlockButtons(chKey);
    try {
      const res = await fn(chKey, patch);
      if (res && res.ok) {
        if (res.d5 && typeof res.d5 === "object") {
          if (!aqua.info) aqua.info = {};
          aqua.info.d5 = res.d5;
          if (res.d5[chKey]) aquaSyncChannel(chKey, res.d5[chKey], true);
          aquaUpdateHeroLive();
        } else {
          aquaSyncChannel(chKey, Object.assign({}, draft), true);
        }
        aquaRenderChannel(chKey);
        toast(`Đã áp dụng cấu hình ${AQUA_CHANNEL_LABELS[chKey] || chKey} D5 NEXT.`);
      } else {
        toast((res && res.error) ? String(res.error) : "Không áp dụng được cấu hình kênh.", true);
      }
    } catch (e) {
      toast((e && e.message) || "Lỗi khi ghi cấu hình kênh.", true);
    } finally {
      aqua.busy[chKey] = false;
      aquaUpdateBlockButtons(chKey);
    }
  }

  // -------------------- Lighting: Brightness / On-Off --------------------
  function aquaRenderLightBar(device) {
    const wrap = $(`aqua-light-bar-${device}`);
    const card = $(`aqua-light-${device}`);
    if (!wrap) return;
    wrap.innerHTML = "";
    const conn = aquaDeviceConnected(device);
    if (card) card.classList.toggle("aqua-is-offline", !conn);

    const k = `light:${device}`;
    const draft = aqua.draft[k];
    const base = aqua.base[k];
    const devInfo = aqua.info && aqua.info[device];

    if (!draft || !devInfo || !devInfo.ok) {
      const empty = document.createElement("div");
      empty.className = "aqua-empty-state";
      empty.textContent = (devInfo && !devInfo.ok && devInfo.error) ? String(devInfo.error) : "Chưa có dữ liệu";
      wrap.appendChild(empty);
      return;
    }

    const devName = device === "d5" ? "D5 NEXT" : "LEAKSHIELD";
    const top = document.createElement("div");
    top.className = "aqua-light-bar-top";

    const swGrp = document.createElement("div");
    swGrp.className = "aqua-light-sw-group";
    const swLbl = document.createElement("span");
    swLbl.textContent = draft.on ? "Bật đèn" : "Tắt đèn";
    const sw = document.createElement("button");
    sw.type = "button";
    sw.className = "watch-switch";
    sw.setAttribute("role", "switch");
    sw.setAttribute("aria-checked", draft.on ? "true" : "false");
    sw.setAttribute("aria-label", `Bật hoặc tắt đèn ${devName}`);
    const knob = document.createElement("span");
    knob.className = "knob";
    sw.appendChild(knob);
    sw.addEventListener("click", () => {
      draft.on = !draft.on;
      setSwitch(sw, draft.on);
      swLbl.textContent = draft.on ? "Bật đèn" : "Tắt đèn";
      aquaUpdateBlockButtons(k);
    });
    swGrp.append(swLbl, sw);

    const slWrap = document.createElement("div");
    slWrap.className = "leica-slider-wrap";
    const brMicro = document.createElement("span");
    brMicro.className = "micro-label";
    brMicro.textContent = "ĐỘ SÁNG";

    const track = document.createElement("div");
    track.className = "leica-track";
    const rng = document.createElement("input");
    rng.type = "range";
    rng.min = "0";
    rng.max = "100";
    rng.step = "1";
    rng.value = String(Math.round(draft.brightness));
    rng.setAttribute("aria-label", `Độ sáng đèn ${devName}`);
    const ticks = document.createElement("div");
    ticks.className = "leica-ticks";
    ticks.setAttribute("aria-hidden", "true");
    track.append(rng, ticks);

    const readout = document.createElement("span");
    readout.className = "slider-readout";
    readout.textContent = `${Math.round(draft.brightness)}%`;

    rng.addEventListener("input", () => {
      draft.brightness = Number(rng.value);
      readout.textContent = `${draft.brightness}%`;
      aquaUpdateBlockButtons(k);
    });
    slWrap.append(brMicro, track, readout);

    top.append(swGrp, slWrap);
    wrap.appendChild(top);

    const foot = aquaBuildFooter(
      k,
      () => {
        if (!base) return;
        aqua.draft[k] = { brightness: base.brightness, on: base.on };
        aquaRenderLightBar(device);
      },
      () => aquaApplyLight(device)
    );
    wrap.appendChild(foot);
    aquaUpdateBlockButtons(k);
  }

  async function aquaApplyLight(device) {
    const k = `light:${device}`;
    const draft = aqua.draft[k];
    const base = aqua.base[k];
    if (!draft || !base || !aquaDeviceConfigurable(device)) return;

    const fn = aquaApi("aqua_set_light");
    if (!fn) {
      toast("Chưa có dữ liệu (API chưa sẵn sàng).", true);
      return;
    }

    const patch = {};
    if (Math.round(draft.brightness) !== Math.round(base.brightness)) patch.brightness = Math.round(draft.brightness);
    if (!!draft.on !== !!base.on) patch.on = !!draft.on;
    if (!Object.keys(patch).length) return;

    aqua.busy[k] = true;
    aquaUpdateBlockButtons(k);
    try {
      const res = await fn(device, patch);
      if (res && res.ok) {
        const devData = res[device];
        if (devData && typeof devData === "object") {
          if (!aqua.info) aqua.info = {};
          aqua.info[device] = devData;
          if (devData.light) aquaSyncLight(device, devData.light, true);
          aquaUpdateHeroLive();
        } else {
          aquaSyncLight(device, draft, true);
        }
        aquaRenderLightBar(device);
        toast(`Đã áp dụng độ sáng đèn ${device === "d5" ? "D5 NEXT" : "LEAKSHIELD"}.`);
      } else {
        toast((res && res.error) ? String(res.error) : "Không áp dụng được cài đặt đèn.", true);
      }
    } catch (e) {
      toast((e && e.message) || "Lỗi khi ghi cài đặt đèn.", true);
    } finally {
      aqua.busy[k] = false;
      aquaUpdateBlockButtons(k);
    }
  }

  // -------------------- Lighting: Dynamic RGB Zones --------------------
  function aquaRenderRgbZone(device, zone) {
    const box = $(`aqua-rgb-${device}-${zone}`);
    if (!box) return;
    box.innerHTML = "";

    const zoneKey = `${device}:${zone}`;
    const blockKey = `rgb:${zoneKey}`;
    const zoneTitle = AQUA_ZONE_LABELS[zoneKey] || zone;
    const devName = device === "d5" ? "D5 NEXT" : "LEAKSHIELD";

    const head = document.createElement("div");
    head.className = "aqua-zone-head";
    const title = document.createElement("span");
    title.className = "aqua-zone-title";
    title.textContent = zoneTitle;
    head.appendChild(title);
    box.appendChild(head);

    const draft = aqua.draft[blockKey];
    const base = aqua.base[blockKey];
    const devInfo = aqua.info && aqua.info[device];

    if (!draft || !devInfo || !devInfo.ok) {
      const empty = document.createElement("div");
      empty.className = "aqua-empty-state";
      empty.textContent = "Chưa có dữ liệu";
      box.appendChild(empty);
      return;
    }

    const effects = aquaEffectsFor(device);
    const effDef = aquaFindEffect(device, draft.effect);

    const fields = document.createElement("div");
    fields.className = "aqua-zone-fields";

    // Effect dropdown
    const effBlock = document.createElement("div");
    effBlock.className = "field-block";
    const effLbl = document.createElement("span");
    effLbl.className = "field-label";
    effLbl.textContent = "Hiệu ứng";
    const effSel = document.createElement("select");
    effSel.className = "glass-select";
    effSel.setAttribute("aria-label", `Hiệu ứng ${zoneTitle} ${devName}`);

    if (!effDef) {
      const unkOpt = document.createElement("option");
      unkOpt.value = "";
      unkOpt.textContent = "Hiệu ứng khác (đặt từ aquasuite)";
      unkOpt.selected = true;
      effSel.appendChild(unkOpt);
    }
    effects.forEach((ef) => {
      const opt = document.createElement("option");
      opt.value = String(ef.id);
      opt.textContent = String(ef.name || ef.id);
      if (effDef && ef.id === effDef.id) opt.selected = true;
      effSel.appendChild(opt);
    });

    effSel.addEventListener("change", () => {
      const picked = effSel.value;
      if (!picked) {
        draft.effect = null;
      } else {
        draft.effect = picked;
        const nextDef = aquaFindEffect(device, picked);
        if (nextDef) aquaEnsureRgbDefaults(draft, nextDef);
      }
      aquaRenderRgbZone(device, zone);
    });

    effBlock.append(effLbl, effSel);
    fields.appendChild(effBlock);

    if (!effDef) {
      const unkNote = document.createElement("div");
      unkNote.className = "aqua-unknown-eff-note";
      const rawSuffix = draft.effect_raw != null ? ` (mã #${draft.effect_raw})` : "";
      unkNote.textContent = `Hiệu ứng khác (đặt từ aquasuite)${rawSuffix}. Chọn một hiệu ứng trong danh sách ở trên để chỉnh sửa.`;
      fields.appendChild(unkNote);
    } else {
      aquaEnsureRgbDefaults(draft, effDef);

      // 1. Colors
      const cSpec = effDef.colors || {};
      const cMin = Math.max(0, Number(cSpec.min || 0));
      const cMax = Math.max(cMin, Number(cSpec.max || 0));
      const cLabels = Array.isArray(cSpec.labels) ? cSpec.labels : [];

      if (cMax > 0) {
        const colBlock = document.createElement("div");
        colBlock.className = "field-block";
        const colLbl = document.createElement("span");
        colLbl.className = "field-label";
        colLbl.textContent = cMax > 1 ? `Màu sắc (${draft.colors.length}/${cMax})` : "Màu sắc";
        colBlock.appendChild(colLbl);

        const colList = document.createElement("div");
        colList.className = "aqua-color-list";

        draft.colors.forEach((hexVal, ci) => {
          const item = document.createElement("div");
          item.className = "aqua-color-item";

          const topRow = document.createElement("div");
          topRow.className = "aqua-color-item-top";

          const inp = document.createElement("input");
          inp.type = "color";
          inp.className = "color-input";
          inp.value = aquaValidHex(hexVal);
          const lblTxt = cLabels[ci] ? String(cLabels[ci]) : `Màu ${ci + 1}`;
          inp.setAttribute("aria-label", `${lblTxt} - ${zoneTitle} ${devName}`);

          const lblSpan = document.createElement("span");
          lblSpan.className = "aqua-color-lbl";
          lblSpan.textContent = lblTxt;

          const hexSpan = document.createElement("span");
          hexSpan.className = "aqua-color-hex";
          hexSpan.textContent = inp.value.toUpperCase();

          inp.addEventListener("input", () => {
            draft.colors[ci] = aquaValidHex(inp.value);
            hexSpan.textContent = draft.colors[ci].toUpperCase();
            aquaUpdateBlockButtons(blockKey);
          });

          topRow.append(inp, lblSpan, hexSpan);

          if (draft.colors.length > cMin) {
            const delBtn = document.createElement("button");
            delBtn.type = "button";
            delBtn.className = "aqua-icon-btn";
            delBtn.textContent = "×";
            delBtn.setAttribute("aria-label", `Xoá ${lblTxt}`);
            delBtn.addEventListener("click", () => {
              draft.colors.splice(ci, 1);
              aquaRenderRgbZone(device, zone);
            });
            topRow.appendChild(delBtn);
          }

          const swRow = document.createElement("div");
          swRow.className = "aqua-color-swatches";
          SWATCHES.forEach((swHex) => {
            const swBtn = document.createElement("button");
            swBtn.type = "button";
            swBtn.className = "swatch-btn";
            swBtn.style.background = swHex;
            swBtn.title = swHex;
            swBtn.setAttribute("aria-label", `Chọn màu ${swHex}`);
            swBtn.addEventListener("click", () => {
              draft.colors[ci] = aquaValidHex(swHex);
              inp.value = draft.colors[ci];
              hexSpan.textContent = draft.colors[ci].toUpperCase();
              aquaUpdateBlockButtons(blockKey);
            });
            swRow.appendChild(swBtn);
          });

          item.append(topRow, swRow);
          colList.appendChild(item);
        });

        colBlock.appendChild(colList);

        if (draft.colors.length < cMax) {
          const addBtn = document.createElement("button");
          addBtn.type = "button";
          addBtn.className = "glass-pill pill-sm";
          addBtn.style.alignSelf = "flex-start";
          addBtn.textContent = "+ Thêm màu";
          addBtn.addEventListener("click", () => {
            draft.colors.push(SWATCHES[draft.colors.length % SWATCHES.length].toLowerCase());
            aquaRenderRgbZone(device, zone);
          });
          colBlock.appendChild(addBtn);
        }

        fields.appendChild(colBlock);
      }

      // 2. Dynamic Params (sliders)
      (effDef.params || []).forEach((p) => {
        const pRow = document.createElement("div");
        pRow.className = "aqua-param-row";

        const pHead = document.createElement("div");
        pHead.className = "aqua-param-head";
        const pLbl = document.createElement("span");
        pLbl.className = "field-label";
        const lblText = String(p.label || p.key);
        pLbl.textContent = lblText;

        const curVal = aquaFin(draft.params[p.key]) ? Number(draft.params[p.key]) : Number(p.default ?? p.min ?? 0);
        const pVal = document.createElement("span");
        pVal.className = "aqua-param-val";
        pVal.textContent = String(curVal);
        pHead.append(pLbl, pVal);

        const track = document.createElement("div");
        track.className = "leica-track";
        track.style.paddingBottom = "4px";
        const rng = document.createElement("input");
        rng.type = "range";
        rng.min = String(aquaFin(p.min) ? Number(p.min) : 0);
        rng.max = String(aquaFin(p.max) ? Number(p.max) : 100);
        rng.step = "1";
        rng.value = String(curVal);
        rng.setAttribute("aria-label", `${lblText} - ${zoneTitle} ${devName}`);
        rng.addEventListener("input", () => {
          draft.params[p.key] = Number(rng.value);
          pVal.textContent = String(draft.params[p.key]);
          aquaUpdateBlockButtons(blockKey);
        });
        track.appendChild(rng);

        pRow.append(pHead, track);
        fields.appendChild(pRow);
      });

      // 3. Dynamic Flags (switches)
      (effDef.flags || []).forEach((f) => {
        const fRow = document.createElement("div");
        fRow.className = "aqua-flag-row";
        const fLbl = document.createElement("span");
        const lblText = String(f.label || f.key);
        fLbl.textContent = lblText;

        const sw = document.createElement("button");
        sw.type = "button";
        sw.className = "watch-switch";
        sw.setAttribute("role", "switch");
        const checked = !!(draft.flags[f.key] !== undefined ? draft.flags[f.key] : f.default);
        sw.setAttribute("aria-checked", checked ? "true" : "false");
        sw.setAttribute("aria-label", `${lblText} - ${zoneTitle} ${devName}`);
        const knob = document.createElement("span");
        knob.className = "knob";
        sw.appendChild(knob);

        sw.addEventListener("click", () => {
          draft.flags[f.key] = !draft.flags[f.key];
          setSwitch(sw, draft.flags[f.key]);
          aquaUpdateBlockButtons(blockKey);
        });

        fRow.append(fLbl, sw);
        fields.appendChild(fRow);
      });
    }

    box.appendChild(fields);

    const foot = aquaBuildFooter(
      blockKey,
      () => {
        if (!base) return;
        const reverted = aquaCloneRgb(base);
        const bDef = aquaFindEffect(device, reverted.effect);
        if (bDef) aquaEnsureRgbDefaults(reverted, bDef);
        aqua.draft[blockKey] = reverted;
        aquaRenderRgbZone(device, zone);
      },
      () => aquaApplyRgb(device, zone)
    );
    box.appendChild(foot);
    aquaUpdateBlockButtons(blockKey);
  }

  async function aquaApplyRgb(device, zone) {
    const blockKey = `rgb:${device}:${zone}`;
    const draft = aqua.draft[blockKey];
    if (!draft || !draft.effect || !aquaDeviceConfigurable(device)) return;

    const fn = aquaApi("aqua_set_rgb");
    if (!fn) {
      toast("Chưa có dữ liệu (API chưa sẵn sàng).", true);
      return;
    }

    const effDef = aquaFindEffect(device, draft.effect);
    if (!effDef) return;
    aquaEnsureRgbDefaults(draft, effDef);

    const paramsOut = {};
    (effDef.params || []).forEach((p) => { paramsOut[p.key] = Number(draft.params[p.key]); });
    const flagsOut = {};
    (effDef.flags || []).forEach((f) => { flagsOut[f.key] = !!draft.flags[f.key]; });

    const payload = {
      effect: draft.effect,
      colors: draft.colors.slice(),
      params: paramsOut,
      flags: flagsOut,
    };

    aqua.busy[blockKey] = true;
    aquaUpdateBlockButtons(blockKey);
    try {
      const res = await fn(device, zone, payload);
      if (res && res.ok) {
        const devData = res[device];
        if (devData && typeof devData === "object") {
          if (!aqua.info) aqua.info = {};
          aqua.info[device] = devData;
          if (devData.rgb && devData.rgb[zone]) aquaSyncRgb(device, zone, devData.rgb[zone], true);
          aquaUpdateHeroLive();
        } else {
          aquaSyncRgb(device, zone, payload, true);
        }
        aquaRenderRgbZone(device, zone);
        toast(`Đã áp dụng đèn ${AQUA_ZONE_LABELS[`${device}:${zone}`] || zone}.`);
      } else {
        toast((res && res.error) ? String(res.error) : "Không áp dụng được hiệu ứng đèn.", true);
      }
    } catch (e) {
      toast((e && e.message) || "Lỗi khi ghi hiệu ứng đèn.", true);
    } finally {
      aqua.busy[blockKey] = false;
      aquaUpdateBlockButtons(blockKey);
    }
  }

  // -------------------- Stop aquasuite --------------------
  async function aquaStopSuite() {
    if (aqua.stopBusy) return;
    const fn = aquaApi("aqua_stop_suite");
    if (!fn) {
      toast("Chưa có dữ liệu (API chưa sẵn sàng).", true);
      return;
    }
    const ok = await askConfirm({
      eyebrow: "AQUASUITE",
      title: "Tắt aquasuite",
      message: "Tắt aquasuite chạy ngầm? Cảnh báo và tự động hoá của aquasuite sẽ ngừng cho tới khi bạn mở lại hoặc khởi động lại Windows. Cài đặt lưu trong D5 NEXT và LEAKSHIELD giữ nguyên.",
      okText: "Tắt aquasuite",
      cancelText: "Huỷ",
    });
    if (!ok) return;

    // Khoa nut trong luc goi API de chan double click
    aqua.stopBusy = true;
    const stopBtn = $("btn-aqua-stop-suite");
    if (stopBtn) {
      stopBtn.disabled = true;
      stopBtn.textContent = "Đang tắt…";
    }
    aquaUpdateHeroLive();

    try {
      const res = await fn();
      if (res && res.ok) {
        const running = typeof res.running === "boolean" ? res.running : false;
        // Cap nhat live dang nho dem de banner tat ngay
        if (aqua.live && typeof aqua.live === "object") aqua.live.aquasuite = running;
        if (aqua.info && aqua.info.live && typeof aqua.info.live === "object") aqua.info.live.aquasuite = running;
        if (state.tel && state.tel.aqua && typeof state.tel.aqua === "object") state.tel.aqua.aquasuite = running;
        aquaRenderAll();
        aquaUpdateHeroLive();
        toast("Đã tắt aquasuite");
        if (!aqua.loading) await aquaLoadInfo(true, false);
        else setTimeout(() => { if (!aqua.loading) aquaLoadInfo(true, false); }, 350);
      } else {
        if (res && typeof res.running === "boolean") {
          if (aqua.live && typeof aqua.live === "object") aqua.live.aquasuite = res.running;
          if (aqua.info && aqua.info.live && typeof aqua.info.live === "object") aqua.info.live.aquasuite = res.running;
          if (state.tel && state.tel.aqua && typeof state.tel.aqua === "object") state.tel.aqua.aquasuite = res.running;
        }
        toast((res && res.error) ? String(res.error) : "Không tắt được aquasuite.", true);
        aquaUpdateHeroLive();
      }
    } catch (e) {
      toast((e && e.message) || "Không tắt được aquasuite.", true);
    } finally {
      aqua.stopBusy = false;
      if (stopBtn) {
        stopBtn.disabled = false;
        stopBtn.textContent = "Tắt aquasuite";
      }
      aquaUpdateHeroLive();
    }
  }

  // -------------------- Restore Device Backup --------------------
  async function aquaRestoreDevice(device) {
    if (!aquaDeviceConfigurable(device)) return;
    const fn = aquaApi("aqua_restore");
    if (!fn) {
      toast("Chưa có dữ liệu (API chưa sẵn sàng).", true);
      return;
    }
    const devInfo = aqua.info && aqua.info[device];
    const backup = devInfo && devInfo.backup ? String(devInfo.backup) : null;
    if (!backup) return;

    const devName = device === "d5" ? "D5 NEXT" : "LEAKSHIELD";
    const ok = await askConfirm({
      eyebrow: "KHÔI PHỤC CẤU HÌNH GỐC",
      title: `Khôi phục ${devName}?`,
      message: `Đưa ${device === "d5" ? "tốc độ bơm, tốc độ quạt và đèn" : "đèn"} của ${devName} về như lúc sao lưu (${backup})? Các cài đặt khác chỉnh trong aquasuite được giữ nguyên.`,
      okText: "Khôi phục",
      cancelText: "Huỷ",
    });
    if (!ok) return;

    const rKey = `restore:${device}`;
    aqua.busy[rKey] = true;
    aquaUpdateHeroLive();
    if (device === "d5") {
      ["pump", "fan", "light:d5", "rgb:d5:ring", "rgb:d5:header"].forEach(aquaUpdateBlockButtons);
    } else {
      ["light:leak", "rgb:leak:ring"].forEach(aquaUpdateBlockButtons);
    }

    try {
      const res = await fn(device);
      if (res && res.ok) {
        if (res[device] && typeof res[device] === "object") {
          if (!aqua.info) aqua.info = {};
          aqua.info[device] = res[device];
          aquaSyncDevice(device, res[device], true);
        }
        aquaRenderAll();
        toast(`Đã khôi phục cấu hình gốc cho ${devName}.`);
      } else {
        toast((res && res.error) ? String(res.error) : `Không khôi phục được ${devName}.`, true);
      }
    } catch (e) {
      toast((e && e.message) || `Lỗi khi khôi phục ${devName}.`, true);
    } finally {
      aqua.busy[rKey] = false;
      aquaUpdateHeroLive();
      if (device === "d5") {
        ["pump", "fan", "light:d5", "rgb:d5:ring", "rgb:d5:header"].forEach(aquaUpdateBlockButtons);
      } else {
        ["light:leak", "rgb:leak:ring"].forEach(aquaUpdateBlockButtons);
      }
    }
  }

  // =========================================================================
  //  VGA CONTROL (THONG SO, LED, FAN — ROG ASTRAL RTX 5080)
  // =========================================================================
  const VGA_HIST_MAX = 180; // ~3 phut (1 mau/giay)
  const VGA_LED_MODES = [
    { key: "static", label: "Tĩnh" },
    { key: "breathing", label: "Thở" },
    { key: "rainbow", label: "Cầu vồng" },
    { key: "off", label: "Tắt đèn" },
  ];
  const VGA_UNSUP_REASON = "Bản này chưa hỗ trợ";
  const VGA_CTL_DEFAULT = {
    led: { enabled: false, mode: "static", color: "#FF0000", brightness: 100, speed: 50 },
    fan: { enabled: false, mode: "fixed", fixed_pct: 40, curve: [[30, 30], [50, 40], [65, 60], [80, 100]] },
  };
  const vgaCtl = {
    info: null,       // { ok, led: { supported, verified, reason, firmware, count }, fan: { supported, reason, count, min_pct, max_pct, pct, rpm } }
    loading: false,
    saveTimer: null,
    pendingPatch: null,
    lastSaved: null,  // Ban sao cau hinh da luu gan nhat de hoan lai khi luu loi
    lastSavedSeq: 0,
    seq: 0,           // Dem thu tu thao tac nguoi dung, chan phan hoi cu de thao tac moi
  };

  function vgaCloneCfg(v) {
    const src = (v && typeof v === "object") ? v : {};
    const l = (src.led && typeof src.led === "object") ? src.led : {};
    const f = (src.fan && typeof src.fan === "object") ? src.fan : {};
    const curve = Array.isArray(f.curve) && f.curve.length >= 2
      ? f.curve.map((p) => [Number(p[0]), Number(p[1])])
      : VGA_CTL_DEFAULT.fan.curve.map((p) => [...p]);
    return {
      led: {
        enabled: !!l.enabled,
        mode: VGA_LED_MODES.some((m) => m.key === l.mode) ? l.mode : VGA_CTL_DEFAULT.led.mode,
        color: (typeof l.color === "string" && /^#[0-9a-fA-F]{6}$/.test(l.color)) ? l.color : VGA_CTL_DEFAULT.led.color,
        brightness: Number.isFinite(Number(l.brightness))
          ? Math.max(0, Math.min(100, Math.round(Number(l.brightness))))
          : VGA_CTL_DEFAULT.led.brightness,
        speed: Number.isFinite(Number(l.speed))
          ? Math.max(0, Math.min(100, Math.round(Number(l.speed))))
          : VGA_CTL_DEFAULT.led.speed,
      },
      fan: {
        enabled: !!f.enabled,
        mode: (f.mode === "fixed" || f.mode === "curve") ? f.mode : VGA_CTL_DEFAULT.fan.mode,
        fixed_pct: Number.isFinite(Number(f.fixed_pct))
          ? Math.max(0, Math.min(100, Math.round(Number(f.fixed_pct))))
          : VGA_CTL_DEFAULT.fan.fixed_pct,
        curve,
      },
    };
  }

  function vgaEnsureCfg() {
    if (!state.cfg) return vgaCloneCfg(null);
    if (!state.cfg.vga || typeof state.cfg.vga !== "object") state.cfg.vga = {};
    const v = state.cfg.vga;
    if (!v.led || typeof v.led !== "object") v.led = {};
    const led = v.led;
    led.enabled = !!led.enabled;
    if (!VGA_LED_MODES.some((m) => m.key === led.mode)) led.mode = VGA_CTL_DEFAULT.led.mode;
    if (typeof led.color !== "string" || !/^#[0-9a-fA-F]{6}$/.test(led.color)) led.color = VGA_CTL_DEFAULT.led.color;
    led.brightness = Number.isFinite(Number(led.brightness))
      ? Math.max(0, Math.min(100, Math.round(Number(led.brightness))))
      : VGA_CTL_DEFAULT.led.brightness;
    led.speed = Number.isFinite(Number(led.speed))
      ? Math.max(0, Math.min(100, Math.round(Number(led.speed))))
      : VGA_CTL_DEFAULT.led.speed;

    if (!v.fan || typeof v.fan !== "object") v.fan = {};
    const fan = v.fan;
    fan.enabled = !!fan.enabled;
    if (fan.mode !== "fixed" && fan.mode !== "curve") fan.mode = VGA_CTL_DEFAULT.fan.mode;
    fan.fixed_pct = Number.isFinite(Number(fan.fixed_pct))
      ? Math.max(0, Math.min(100, Math.round(Number(fan.fixed_pct))))
      : VGA_CTL_DEFAULT.fan.fixed_pct;
    if (!Array.isArray(fan.curve) || fan.curve.length < 2) {
      fan.curve = VGA_CTL_DEFAULT.fan.curve.map((p) => [...p]);
    }
    if (!vgaCtl.lastSaved) vgaCtl.lastSaved = vgaCloneCfg(v);
    return v;
  }

  function vgaNormInfo(res) {
    if (!res || typeof res !== "object" || res.ok === false) {
      const r = (res && res.error) ? String(res.error) : VGA_UNSUP_REASON;
      return {
        ok: false,
        led: { supported: false, verified: false, reason: r, firmware: "", count: 0 },
        fan: { supported: false, reason: r, count: 0, min_pct: 30, max_pct: 100, pct: [], rpm: [] },
      };
    }
    const li = (res.led && typeof res.led === "object") ? res.led : {};
    const fi = (res.fan && typeof res.fan === "object") ? res.fan : {};
    return {
      ok: true,
      led: {
        supported: !!li.supported,
        verified: li.verified !== undefined ? !!li.verified : !!li.firmware,
        reason: li.reason ? String(li.reason) : (li.supported ? "" : VGA_UNSUP_REASON),
        firmware: li.firmware ? String(li.firmware) : "",
        count: Number(li.count) || 0,
      },
      fan: {
        supported: !!fi.supported,
        reason: fi.reason ? String(fi.reason) : (fi.supported ? "" : VGA_UNSUP_REASON),
        count: Number(fi.count) || 0,
        min_pct: fi.min_pct != null && Number.isFinite(Number(fi.min_pct)) ? Math.max(0, Math.min(100, Math.round(Number(fi.min_pct)))) : 30,
        max_pct: fi.max_pct != null && Number.isFinite(Number(fi.max_pct)) ? Math.max(10, Math.min(100, Math.round(Number(fi.max_pct)))) : 100,
        pct: Array.isArray(fi.pct) ? fi.pct : [],
        rpm: Array.isArray(fi.rpm) ? fi.rpm : [],
      },
    };
  }

  async function vgaLoadInfo() {
    if (vgaCtl.loading) return;
    vgaCtl.loading = true;
    try {
      const fn = api() && typeof api().vga_ctl_info === "function" ? api().vga_ctl_info : null;
      if (!fn) {
        vgaCtl.info = vgaNormInfo(null);
      } else {
        const res = await fn();
        vgaCtl.info = vgaNormInfo(res);
      }
    } catch (_) {
      vgaCtl.info = vgaNormInfo(null);
    } finally {
      vgaCtl.loading = false;
    }
    vgaSyncHomeStatus();
    if (state.view === "gpu") {
      if (state.gpuSub === "led") renderGpuLedPanel();
      else if (state.gpuSub === "fan") renderGpuFanPanel();
    }
  }

  function vgaMergePatch(base, add) {
    const out = Object.assign({}, base || {});
    if (add && add.led) out.led = Object.assign({}, out.led || {}, add.led);
    if (add && add.fan) out.fan = Object.assign({}, out.fan || {}, add.fan);
    return out;
  }

  function vgaRollbackToSaved() {
    const snap = vgaCloneCfg(vgaCtl.lastSaved);
    if (state.cfg) state.cfg.vga = snap;
    vgaEnsureCfg();
    vgaSyncHomeStatus();
    if (state.view === "gpu") {
      if (state.gpuSub === "led") renderGpuLedPanel();
      else if (state.gpuSub === "fan") renderGpuFanPanel();
    }
  }

  // Moi lan luu cho lan truoc xong, de hoan ve lastSaved luon dung voi may chu.
  function vgaFlushSave() {
    vgaCtl.saveChain = (vgaCtl.saveChain || Promise.resolve()).then(vgaFlushSaveNow);
    return vgaCtl.saveChain;
  }

  async function vgaFlushSaveNow() {
    if (vgaCtl.saveTimer) {
      clearTimeout(vgaCtl.saveTimer);
      vgaCtl.saveTimer = null;
    }
    const patch = vgaCtl.pendingPatch;
    vgaCtl.pendingPatch = null;
    if (!patch) return { ok: true };
    const reqSeq = vgaCtl.seq;
    const fn = api() && typeof api().vga_ctl_save === "function" ? api().vga_ctl_save : null;
    if (!fn) {
      if (reqSeq === vgaCtl.seq && !vgaCtl.pendingPatch) vgaRollbackToSaved();
      toast(VGA_UNSUP_REASON, true);
      return { ok: false, error: VGA_UNSUP_REASON };
    }
    try {
      const res = await fn(patch);
      if (res && res.ok) {
        if (reqSeq >= vgaCtl.lastSavedSeq) {
          vgaCtl.lastSavedSeq = reqSeq;
          vgaCtl.lastSaved = vgaCloneCfg(res.vga || vgaEnsureCfg());
        }
        // Chi ap phan hoi ve state neu khong co thao tac moi hon cua nguoi dung
        if (reqSeq === vgaCtl.seq && !vgaCtl.pendingPatch) {
          if (res.vga && state.cfg) {
            state.cfg.vga = vgaCloneCfg(res.vga);
            vgaEnsureCfg();
          }
          vgaSyncHomeStatus();
        }
        return res;
      }
      if (reqSeq === vgaCtl.seq && !vgaCtl.pendingPatch) {
        vgaRollbackToSaved();
      }
      toast((res && res.error) || "Không lưu được cấu hình card.", true);
      return res || { ok: false };
    } catch (e) {
      if (reqSeq === vgaCtl.seq && !vgaCtl.pendingPatch) {
        vgaRollbackToSaved();
      }
      toast((e && e.message) || VGA_UNSUP_REASON, true);
      return { ok: false };
    }
  }

  function vgaSave(patch) {
    vgaCtl.seq += 1;
    vgaCtl.pendingPatch = vgaMergePatch(vgaCtl.pendingPatch, patch);
    vgaSyncHomeStatus();
    return vgaFlushSave();
  }

  function vgaQueueSave(patch, delayMs = 250) {
    vgaCtl.seq += 1;
    vgaCtl.pendingPatch = vgaMergePatch(vgaCtl.pendingPatch, patch);
    vgaSyncHomeStatus();
    if (vgaCtl.saveTimer) clearTimeout(vgaCtl.saveTimer);
    vgaCtl.saveTimer = setTimeout(() => {
      vgaCtl.saveTimer = null;
      vgaFlushSave();
    }, delayMs);
  }

  function vgaLedModeLabel(mode) {
    const m = VGA_LED_MODES.find((x) => x.key === mode);
    return m ? m.label : "Tĩnh";
  }

  function vgaSyncHomeStatus() {
    const cfg = vgaEnsureCfg();
    const info = vgaCtl.info;

    // LED trang chu
    const lDot = $("st-dot-vga-led"), lSub = $("st-sub-vga-led"), lTxt = $("st-txt-vga-led");
    if (lDot && lSub && lTxt) {
      if (info && !info.led.supported) {
        lDot.className = "dot dot-muted";
        lSub.textContent = info.led.reason || VGA_UNSUP_REASON;
        lTxt.textContent = "Không hỗ trợ";
        lTxt.classList.add("offline");
      } else if (!cfg.led.enabled) {
        lDot.className = "dot dot-muted";
        lSub.textContent = "Mặc định tắt";
        lTxt.textContent = "Đang tắt";
        lTxt.classList.add("offline");
      } else {
        lDot.className = "dot dot-emerald";
        lSub.textContent = cfg.led.mode === "off"
          ? "Tắt đèn"
          : `${vgaLedModeLabel(cfg.led.mode)} · ${cfg.led.brightness}%`;
        lTxt.textContent = "Hoạt động";
        lTxt.classList.remove("offline");
      }
    }

    // Fan trang chu
    const fDot = $("st-dot-vga-fan"), fSub = $("st-sub-vga-fan"), fTxt = $("st-txt-vga-fan");
    if (fDot && fSub && fTxt) {
      if (info && !info.fan.supported) {
        fDot.className = "dot dot-muted";
        fSub.textContent = info.fan.reason || VGA_UNSUP_REASON;
        fTxt.textContent = "Không hỗ trợ";
        fTxt.classList.add("offline");
      } else if (!cfg.fan.enabled) {
        fDot.className = "dot dot-muted";
        fSub.textContent = "Card tự quản";
        fTxt.textContent = "Đang tắt";
        fTxt.classList.add("offline");
      } else {
        fDot.className = "dot dot-emerald";
        fSub.textContent = cfg.fan.mode === "fixed"
          ? `Cố định ${cfg.fan.fixed_pct}%`
          : "Đường cong GPU";
        fTxt.textContent = "Hoạt động";
        fTxt.classList.remove("offline");
      }
    }
  }

  function vgaRecordTelemetry(tel) {
    if (!tel) return;
    const h = state.gpuHist;
    const pushVal = (arr, maxKey, raw) => {
      if (raw == null || !isFinite(Number(raw))) return;
      const v = Number(raw);
      arr.push(v);
      if (arr.length > VGA_HIST_MAX) arr.shift();
      if (h[maxKey] == null || v > h[maxKey]) h[maxKey] = v;
    };
    pushVal(h.temp, "maxTemp", tel.gpu_temp);
    pushVal(h.usage, "maxUsage", tel.gpu_usage);
    pushVal(h.pwr, "maxPwr", tel.gpu_power);
  }

  function renderGpuSparkChart(boxId, pts, opts) {
    const box = $(boxId);
    if (!box) return;
    const W = Math.max(220, Math.round(box.clientWidth || 440));
    const H = 96;
    if (!pts || pts.length < 2) {
      const cur = pts && pts.length === 1 ? `${Math.round(pts[0])}${opts.unit}` : "--";
      box.innerHTML = `<div class="gpu-chart-wait">Đang gom dữ liệu (${cur})...</div>`;
      return;
    }
    const padL = 34, padR = 8, padT = 8, padB = 18;
    const cw = W - padL - padR;
    const ch = H - padT - padB;
    const lo = opts.lo != null ? opts.lo : Math.max(0, Math.floor(Math.min(...pts) - 5));
    const hi = opts.hi != null ? Math.max(opts.hi, Math.ceil(Math.max(...pts) + 5)) : Math.max(lo + 10, Math.ceil(Math.max(...pts) * 1.15));
    const n = Math.max(pts.length, 60);
    const x = (i) => padL + cw - (pts.length - 1 - i) * (cw / (n - 1));
    const y = (v) => padT + ch - ((Math.max(lo, Math.min(hi, v)) - lo) / (hi - lo)) * ch;
    const d = pts.map((v, i) => (i ? "L" : "M") + x(i).toFixed(1) + " " + y(v).toFixed(1)).join(" ");
    const x0 = x(0).toFixed(1);
    const xLast = x(pts.length - 1).toFixed(1);
    const yLast = y(pts[pts.length - 1]).toFixed(1);
    const gid = `gpug-${boxId}`;
    const spanSec = n - 1;
    const leftLbl = spanSec >= 120 ? `${Math.round(spanSec / 60)} phút trước` : `${spanSec} giây trước`;
    box.innerHTML = `<svg width="${W}" height="${H}" viewBox="0 0 ${W} ${H}" style="display:block;width:100%">
      <defs>
        <linearGradient id="${gid}" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stop-color="${opts.color}" stop-opacity="0.26"/>
          <stop offset="100%" stop-color="${opts.color}" stop-opacity="0"/>
        </linearGradient>
      </defs>
      <line x1="${padL}" y1="${padT}" x2="${W - padR}" y2="${padT}" stroke="var(--curve-grid)" stroke-width="1"/>
      <line x1="${padL}" y1="${padT + ch / 2}" x2="${W - padR}" y2="${padT + ch / 2}" stroke="var(--curve-grid)" stroke-width="1"/>
      <line x1="${padL}" y1="${padT + ch}" x2="${W - padR}" y2="${padT + ch}" stroke="var(--curve-grid)" stroke-width="1"/>
      <text x="${padL - 5}" y="${padT + 8}" text-anchor="end" font-size="9.5" fill="var(--text-muted)">${hi}${opts.unit}</text>
      <text x="${padL - 5}" y="${padT + ch}" text-anchor="end" font-size="9.5" fill="var(--text-muted)">${lo}${opts.unit}</text>
      <path d="${d} L ${xLast} ${padT + ch} L ${x0} ${padT + ch} Z" fill="url(#${gid})"/>
      <path d="${d}" fill="none" stroke="${opts.color}" stroke-width="1.9" stroke-linejoin="round" stroke-linecap="round"/>
      <circle cx="${xLast}" cy="${yLast}" r="3.2" fill="${opts.color}"/>
      <text x="${padL}" y="${H - 3}" font-size="9.5" fill="var(--text-muted)">${leftLbl}</text>
      <text x="${W - padR}" y="${H - 3}" text-anchor="end" font-size="9.5" fill="var(--text-muted)">bây giờ</text>
    </svg>`;
  }

  function renderGpuInfoCharts() {
    const h = state.gpuHist;
    const tel = state.tel || {};
    const setT = (id, v) => { const el = $(id); if (el) el.textContent = v; };
    setT("gpu-ch-temp-now", tel.gpu_temp != null ? `${Math.round(tel.gpu_temp)}°C` : "--°C");
    setT("gpu-ch-temp-max", h.maxTemp != null ? `Cao nhất ${Math.round(h.maxTemp)}°` : "Cao nhất --°");
    setT("gpu-ch-usage-now", tel.gpu_usage != null ? `${Math.round(tel.gpu_usage)}%` : "--%");
    setT("gpu-ch-usage-max", h.maxUsage != null ? `Cao nhất ${Math.round(h.maxUsage)}%` : "Cao nhất --%");
    setT("gpu-ch-pwr-now", tel.gpu_power != null ? `${Math.round(tel.gpu_power)} W` : "-- W");
    setT("gpu-ch-pwr-max", h.maxPwr != null ? `Cao nhất ${Math.round(h.maxPwr)} W` : "Cao nhất -- W");

    renderGpuSparkChart("gpu-chart-temp", h.temp, { lo: 20, hi: 85, unit: "°", color: "var(--accent-2)" });
    renderGpuSparkChart("gpu-chart-usage", h.usage, { lo: 0, hi: 100, unit: "%", color: "var(--accent-hi)" });
    renderGpuSparkChart("gpu-chart-pwr", h.pwr, { lo: 0, hi: null, unit: "W", color: "var(--emerald)" });
  }

  function renderGpuLedPanel() {
    const card = $("gpu-led-card");
    if (!card) return;
    const cfg = vgaEnsureCfg().led;
    const info = vgaCtl.info ? vgaCtl.info.led : null;
    const supported = info ? !!info.supported : false;
    const reason = info ? (info.reason || VGA_UNSUP_REASON) : "Đang kiểm tra phần cứng...";
    const active = supported && !!cfg.enabled;
    const showColor = cfg.mode === "static" || cfg.mode === "breathing";
    const showSpeed = cfg.mode === "breathing" || cfg.mode === "rainbow";
    const metaParts = [];
    if (info && info.supported) {
      if (info.firmware) metaParts.push(`FW ${info.firmware}`);
      else if (!info.verified) metaParts.push("Sẽ kiểm tra card khi bật");
      if (info.count > 0) metaParts.push(`${info.count} vùng LED`);
    }

    card.innerHTML = `
      <div class="panel-head-row">
        <div>
          <div class="micro-label">VGA ILLUMINATION</div>
          <div class="panel-title-row">
            <h2>LED ROG Astral RTX 5080</h2>
            <span class="title-hint">${esc(metaParts.length ? metaParts.join(" · ") : "mặc định tắt để tránh gửi lệnh khi gắn block nước")}</span>
          </div>
        </div>
      </div>

      <div class="vga-master-row">
        <div class="vga-master-copy">
          <strong>Điều khiển LED card</strong>
          <span>${supported ? (active ? "Đang bật điều khiển LED từ Astryx" : "Mặc định tắt") : esc(reason)}</span>
        </div>
        <div class="vga-master-right">
          <span class="vga-state-tag${active ? " on" : ""}">${supported ? (active ? "Đang bật" : "Đang tắt") : "Không hỗ trợ"}</span>
          <button class="watch-switch" id="sw-vga-led-en" type="button" role="switch" aria-checked="${active ? "true" : "false"}" ${supported ? "" : "disabled"}><span class="knob"></span></button>
        </div>
      </div>

      ${!supported ? `
        <div class="vga-notice vga-notice-unsup">
          <span class="dot dot-muted"></span>
          <span>${esc(reason)}</span>
        </div>
      ` : (!active ? `
        <div class="vga-notice">
          <span class="dot dot-muted"></span>
          <span>Đang tắt: Astryx không gửi lệnh nào tới card.</span>
        </div>
      ` : "")}

      <div class="hairline hairline-tight"></div>

      <div class="vga-ctl-body${active ? "" : " is-disabled"}" id="vga-led-body">
        <div class="field-block">
          <span class="field-label">Hiệu ứng</span>
          <div class="seg-trough seg-compact vga-mode-seg" id="vga-led-mode-seg">
            ${VGA_LED_MODES.map((m) => `<button type="button" data-mode="${m.key}" class="${cfg.mode === m.key ? "active" : ""}" ${active ? "" : "disabled"}>${esc(m.label)}</button>`).join("")}
          </div>
        </div>

        <div class="vga-ctl-grid">
          <div class="field-block${showColor ? "" : " vga-field-dim"}">
            <span class="field-label">Màu sắc</span>
            <div class="color-row">
              <input class="color-input" id="col-vgaled" type="color" value="${esc(cfg.color)}" ${active && showColor ? "" : "disabled"} />
              ${SWATCHES.map((sw) => `<button type="button" class="swatch-btn${cfg.color.toLowerCase() === sw.toLowerCase() ? " active" : ""}" data-sw="${sw}" style="background:${sw}" title="${sw}" ${active && showColor ? "" : "disabled"}></button>`).join("")}
            </div>
          </div>

          <div class="field-block${cfg.mode === "off" ? " vga-field-dim" : ""}">
            <span class="field-label">Độ sáng (<span id="val-vgaled-br">${cfg.brightness}</span>%)</span>
            <div class="leica-track">
              <input type="range" id="rng-vgaled-br" min="0" max="100" value="${cfg.brightness}" ${active && cfg.mode !== "off" ? "" : "disabled"} />
            </div>
          </div>

          <div class="field-block${showSpeed ? "" : " vga-field-dim"}">
            <span class="field-label">Tốc độ (<span id="val-vgaled-spd">${cfg.speed}</span>%)</span>
            <div class="leica-track">
              <input type="range" id="rng-vgaled-spd" min="0" max="100" value="${cfg.speed}" ${active && showSpeed ? "" : "disabled"} />
            </div>
          </div>
        </div>
      </div>
    `;

    const sw = card.querySelector("#sw-vga-led-en");
    if (sw && supported) {
      sw.addEventListener("click", async () => {
        const cur = vgaEnsureCfg().led;
        if (!cur.enabled) {
          const ok = await askConfirm({
            eyebrow: "ĐIỀU KHIỂN LED CARD",
            title: "Bật điều khiển LED card đồ họa?",
            message: "Tính năng này mặc định tắt vì card gắn block nước. Khi bật, Astryx sẽ bắt đầu gửi lệnh điều khiển LED xuống card.",
            okText: "Bật điều khiển",
            cancelText: "Giữ tắt",
          });
          if (!ok) return;
          vgaEnsureCfg().led.enabled = true;
          renderGpuLedPanel();
          vgaSave({ led: { enabled: true } });
        } else {
          cur.enabled = false;
          renderGpuLedPanel();
          vgaSave({ led: { enabled: false } });
        }
      });
    }

    if (!active) return;

    card.querySelectorAll("#vga-led-mode-seg button").forEach((b) => {
      b.addEventListener("click", () => {
        const cur = vgaEnsureCfg().led;
        const mode = b.dataset.mode;
        if (!mode || mode === cur.mode) return;
        cur.mode = mode;
        renderGpuLedPanel();
        vgaSave({ led: { mode } });
      });
    });

    const colInp = card.querySelector("#col-vgaled");
    if (colInp) {
      colInp.addEventListener("input", () => {
        const cur = vgaEnsureCfg().led;
        cur.color = colInp.value;
        vgaQueueSave({ led: { color: cur.color } }, 250);
      });
      colInp.addEventListener("change", () => {
        const cur = vgaEnsureCfg().led;
        cur.color = colInp.value;
        vgaSave({ led: { color: cur.color } });
      });
      card.querySelectorAll(".swatch-btn").forEach((b) => {
        b.addEventListener("click", () => {
          const cur = vgaEnsureCfg().led;
          cur.color = b.dataset.sw;
          colInp.value = cur.color;
          renderGpuLedPanel();
          vgaSave({ led: { color: cur.color } });
        });
      });
    }

    const brRng = card.querySelector("#rng-vgaled-br");
    if (brRng) {
      brRng.addEventListener("input", () => {
        const cur = vgaEnsureCfg().led;
        cur.brightness = Number(brRng.value);
        const lbl = $("val-vgaled-br");
        if (lbl) lbl.textContent = String(cur.brightness);
        vgaQueueSave({ led: { brightness: cur.brightness } }, 250);
      });
      brRng.addEventListener("change", () => {
        const cur = vgaEnsureCfg().led;
        cur.brightness = Number(brRng.value);
        vgaSave({ led: { brightness: cur.brightness } });
      });
    }

    const spdRng = card.querySelector("#rng-vgaled-spd");
    if (spdRng) {
      spdRng.addEventListener("input", () => {
        const cur = vgaEnsureCfg().led;
        cur.speed = Number(spdRng.value);
        const lbl = $("val-vgaled-spd");
        if (lbl) lbl.textContent = String(cur.speed);
        vgaQueueSave({ led: { speed: cur.speed } }, 250);
      });
      spdRng.addEventListener("change", () => {
        const cur = vgaEnsureCfg().led;
        cur.speed = Number(spdRng.value);
        vgaSave({ led: { speed: cur.speed } });
      });
    }
  }

  function vgaFanLiveSummary(info) {
    if (!info || !info.supported) return "";
    const parts = [];
    if (info.count > 0) parts.push(`${info.count} quạt`);
    if (info.rpm && info.rpm.length) parts.push(info.rpm.map((r) => `${Math.round(r)} RPM`).join(" / "));
    else if (info.pct && info.pct.length) parts.push(info.pct.map((p) => `${Math.round(p)}%`).join(" / "));
    return parts.join(" · ");
  }

  function renderGpuFanPanel() {
    const card = $("gpu-fan-card");
    if (!card) return;
    const cfg = vgaEnsureCfg().fan;
    const info = vgaCtl.info ? vgaCtl.info.fan : null;
    const supported = info ? !!info.supported : false;
    const reason = info ? (info.reason || VGA_UNSUP_REASON) : "Đang kiểm tra phần cứng...";
    const active = supported && !!cfg.enabled;
    const minPct = info ? info.min_pct : 30;
    const maxPct = info ? info.max_pct : 100;
    const fixedPct = Math.max(minPct, Math.min(maxPct, cfg.fixed_pct));
    const fanHint = vgaFanLiveSummary(info) || "mặc định tắt để card tự quản quạt";

    card.innerHTML = `
      <div class="panel-head-row">
        <div>
          <div class="micro-label">VGA THERMAL CONTROL</div>
          <div class="panel-title-row">
            <h2>Quạt ROG Astral RTX 5080</h2>
            <span class="title-hint">${esc(fanHint)}</span>
          </div>
        </div>
      </div>

      <div class="vga-master-row">
        <div class="vga-master-copy">
          <strong>Điều khiển quạt card</strong>
          <span>${supported ? (active ? "Đang điều khiển quạt card từ Astryx" : "Card tự quản") : esc(reason)}</span>
        </div>
        <div class="vga-master-right">
          <span class="vga-state-tag${active ? " on" : ""}">${supported ? (active ? "Đang bật" : "Card tự quản") : "Không hỗ trợ"}</span>
          <button class="watch-switch" id="sw-vga-fan-en" type="button" role="switch" aria-checked="${active ? "true" : "false"}" ${supported ? "" : "disabled"}><span class="knob"></span></button>
        </div>
      </div>

      ${!supported ? `
        <div class="vga-notice vga-notice-unsup">
          <span class="dot dot-muted"></span>
          <span>${esc(reason)}</span>
        </div>
      ` : (!active ? `
        <div class="vga-notice">
          <span class="dot dot-muted"></span>
          <span>Đang tắt: Astryx không gửi lệnh nào tới card.</span>
        </div>
      ` : "")}

      <div class="hairline hairline-tight"></div>

      <div class="vga-ctl-body${active ? "" : " is-disabled"}" id="vga-fan-body">
        <div class="field-block">
          <span class="field-label">Chế độ điều khiển</span>
          <div class="seg-trough seg-compact vga-mode-seg" id="vga-fan-mode-seg">
            <button type="button" data-mode="fixed" class="${cfg.mode === "fixed" ? "active" : ""}" ${active ? "" : "disabled"}>Cố định %</button>
            <button type="button" data-mode="curve" class="${cfg.mode === "curve" ? "active" : ""}" ${active ? "" : "disabled"}>Đường cong theo nhiệt GPU</button>
          </div>
        </div>

        ${cfg.mode === "fixed" ? `
          <div class="field-block" style="margin-top:12px">
            <span class="field-label">Tốc độ quạt cố định (<span id="val-vgafan-pct">${fixedPct}</span>%) &middot; dải ${minPct}%&ndash;${maxPct}%</span>
            <div class="leica-track">
              <input type="range" id="rng-vgafan-pct" min="${minPct}" max="${maxPct}" value="${fixedPct}" ${active ? "" : "disabled"} />
            </div>
          </div>
        ` : `
          <div class="vga-curve-wrap" style="margin-top:12px">
            <div class="field-label" style="margin-bottom:6px">Đường cong tốc độ theo nhiệt độ GPU (kéo điểm để chỉnh)</div>
            <div class="curve-box" id="vga-fan-curve-box"></div>
          </div>
        `}
      </div>
    `;

    const sw = card.querySelector("#sw-vga-fan-en");
    if (sw && supported) {
      sw.addEventListener("click", async () => {
        const cur = vgaEnsureCfg().fan;
        if (!cur.enabled) {
          const ok = await askConfirm({
            eyebrow: "ĐIỀU KHIỂN QUẠT CARD",
            title: "Bật điều khiển quạt card đồ họa?",
            message: "Mặc định tắt để card tự quản quạt. Khi bật, Astryx sẽ gửi lệnh đặt tốc độ quạt xuống card.",
            okText: "Bật điều khiển",
            cancelText: "Giữ tắt",
          });
          if (!ok) return;
          vgaEnsureCfg().fan.enabled = true;
          renderGpuFanPanel();
          vgaSave({ fan: { enabled: true } });
        } else {
          cur.enabled = false;
          renderGpuFanPanel();
          vgaSave({ fan: { enabled: false } });
        }
      });
    }

    if (cfg.mode === "curve") {
      const box = card.querySelector("#vga-fan-curve-box");
      const liveT = state.tel && state.tel.gpu_temp != null ? Number(state.tel.gpu_temp) : null;
      const chProxy = { source: "gpu", pump: minPct > 0, min_pct: minPct, points: cfg.curve };
      renderFanCurveSvg(box, chProxy, liveT, active, (pts) => {
        const cur = vgaEnsureCfg().fan;
        cur.curve = pts;
        vgaSave({ fan: { curve: pts } });
      });
    }

    if (!active) return;

    card.querySelectorAll("#vga-fan-mode-seg button").forEach((b) => {
      b.addEventListener("click", () => {
        const cur = vgaEnsureCfg().fan;
        const mode = b.dataset.mode;
        if (!mode || mode === cur.mode) return;
        cur.mode = mode;
        renderGpuFanPanel();
        vgaSave({ fan: { mode } });
      });
    });

    const pctRng = card.querySelector("#rng-vgafan-pct");
    if (pctRng) {
      pctRng.addEventListener("input", () => {
        const cur = vgaEnsureCfg().fan;
        cur.fixed_pct = Number(pctRng.value);
        const lbl = $("val-vgafan-pct");
        if (lbl) lbl.textContent = String(cur.fixed_pct);
        vgaQueueSave({ fan: { fixed_pct: cur.fixed_pct } }, 250);
      });
      pctRng.addEventListener("change", () => {
        const cur = vgaEnsureCfg().fan;
        cur.fixed_pct = Number(pctRng.value);
        vgaSave({ fan: { fixed_pct: cur.fixed_pct } });
      });
    }
  }

  function vgaUpdateFanLive() {
    const cfg = vgaEnsureCfg().fan;
    if (cfg.mode !== "curve") return;
    const box = $("vga-fan-curve-box");
    if (!box) return;
    const info = vgaCtl.info ? vgaCtl.info.fan : null;
    const supported = info ? !!info.supported : false;
    const active = supported && !!cfg.enabled;
    const minPct = info ? info.min_pct : 30;
    const liveT = state.tel && state.tel.gpu_temp != null ? Number(state.tel.gpu_temp) : null;
    const chProxy = { source: "gpu", pump: minPct > 0, min_pct: minPct, points: cfg.curve };
    renderFanCurveSvg(box, chProxy, liveT, active, (pts) => {
      const cur = vgaEnsureCfg().fan;
      cur.curve = pts;
      vgaSave({ fan: { curve: pts } });
    });
  }

  function vgaEnter() {
    if (state.gpuSub === "info") renderGpuInfoCharts();
    else if (state.gpuSub === "led") renderGpuLedPanel();
    else if (state.gpuSub === "fan") renderGpuFanPanel();
    vgaLoadInfo();
  }

  // =========================================================================
  //  GLOBAL EVENT WIRING & BOOTSTRAP
  // =========================================================================
  function bindStaticEvents() {
    // Prevent pywebview drag region from intercepting clicks on interactive dock controls
    // Kéo cửa sổ: nhấn giữ chuột trái trên thanh trên cùng (trừ nút bấm) → Windows tự kéo như thanh tiêu đề thật
    $("top-dock").addEventListener("mousedown", (e) => {
      if (e.target.closest("button, input, select, .no-drag")) {
        e.stopPropagation();
        return;
      }
      if (e.button === 0 && e.detail === 1) {
        e.preventDefault();
        if (api() && api().win_begin_drag) api().win_begin_drag();
      }
    });

    // Window controls
    $("btn-win-close").addEventListener("click", () => api().win_close());

    // Navigation
    $("btn-back-home").addEventListener("click", () => navigate("home"));
    $("btn-quick-swap").addEventListener("click", () => {
      if (state.view === "mb") navigate("gpu", state.gpuSub);
      else if (state.view === "gpu") navigate("turzx");
      else if (state.view === "turzx") navigate("aqua");
      else navigate("mb", state.mbSub);
    });
    $("home-mb-trigger").addEventListener("click", () => navigate("mb", "lcd"));
    $("home-gpu-trigger").addEventListener("click", () => navigate("gpu", "info"));
    const homeAqua = $("home-aqua-trigger");
    if (homeAqua) {
      homeAqua.addEventListener("click", () => navigate("aqua"));
      homeAqua.addEventListener("keydown", (e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          navigate("aqua");
        }
      });
    }
    const aquaReload = $("btn-aqua-reload");
    if (aquaReload) aquaReload.addEventListener("click", () => aquaLoadInfo(true, true));
    const aquaStopBtn = $("btn-aqua-stop-suite");
    if (aquaStopBtn) aquaStopBtn.addEventListener("click", () => aquaStopSuite());
    const aquaRestD5 = $("btn-aqua-restore-d5");
    if (aquaRestD5) aquaRestD5.addEventListener("click", () => aquaRestoreDevice("d5"));
    const aquaRestLeak = $("btn-aqua-restore-leak");
    if (aquaRestLeak) aquaRestLeak.addEventListener("click", () => aquaRestoreDevice("leak"));
    const aqPSw = $("sw-aqua-alarm-pressure");
    const aqPInp = $("inp-aqua-alarm-pressure");
    if (aqPSw && aqPInp) {
      aqPSw.addEventListener("click", () => {
        if (!waterHasCfg()) return;
        const curOn = state.cfg.water.alarm_pressure_mbar != null;
        if (curOn) {
          saveWater({ alarm_pressure_mbar: null }, true);
        } else {
          const raw = parseFloat(aqPInp.value);
          const val = Number.isFinite(raw) ? Math.max(-600, Math.min(600, raw)) : water.lastPressureThr;
          water.lastPressureThr = val;
          saveWater({ alarm_pressure_mbar: val }, true);
        }
        aquaUpdateHeroLive();
      });
      aqPInp.addEventListener("change", () => {
        if (!waterHasCfg()) return;
        const raw = parseFloat(aqPInp.value);
        if (!Number.isFinite(raw)) {
          aqPInp.value = String(state.cfg.water.alarm_pressure_mbar ?? water.lastPressureThr);
          return;
        }
        const val = Math.max(-600, Math.min(600, Math.round(raw * 10) / 10));
        aqPInp.value = String(val);
        water.lastPressureThr = val;
        if (state.cfg.water.alarm_pressure_mbar != null) {
          saveWater({ alarm_pressure_mbar: val }, true);
        }
      });
    }
    document.querySelectorAll("[data-nav]").forEach((row) => {
      row.addEventListener("click", () => {
        const [v, s] = row.dataset.nav.split(":");
        navigate(v, s);
      });
    });
    const homeTurzx = $("home-turzx-thumb-btn");
    if (homeTurzx) {
      homeTurzx.addEventListener("keydown", (e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          navigate("turzx");
        }
      });
    }
    const homeTurzxImg = $("home-turzx-thumb-img");
    if (homeTurzxImg) {
      homeTurzxImg.addEventListener("load", () => {
        if (homeTurzxImg.naturalWidth > 0 && homeTurzxImg.naturalHeight > 0) {
          const isPortrait = homeTurzxImg.naturalHeight > homeTurzxImg.naturalWidth;
          const dev = $("home-turzx-device");
          if (dev) dev.classList.toggle("is-portrait", isPortrait);
          const elOr = $("htz-orient");
          if (elOr && turzxHasCfg()) elOr.textContent = isPortrait ? "Dọc" : "Ngang";
        }
      });
      homeTurzxImg.addEventListener("error", () => {
        const ph = $("home-turzx-thumb-ph");
        if (ph) ph.textContent = "Chưa có ảnh xem trước";
        turzxSetHomeThumbImg(null);
      });
    }

    // Settings popover
    const pop = $("settings-popover");
    const gear = $("btn-settings");
    gear.addEventListener("click", (e) => {
      e.stopPropagation();
      const hidden = pop.classList.toggle("hidden");
      gear.classList.toggle("active", !hidden);
      if (!hidden) otaRefreshInfo();
    });
    document.addEventListener("click", (e) => {
      const cm = $("confirm-modal");
      if (cm && !cm.classList.contains("hidden")) return;
      if (!pop.classList.contains("hidden") && !pop.contains(e.target) && !gear.contains(e.target)) {
        pop.classList.add("hidden");
        gear.classList.remove("active");
      }
    });

    document.querySelectorAll("#skin-grid button").forEach((btn) => {
      btn.addEventListener("click", async () => {
        const skin = btn.dataset.skinVal;
        if (!VALID_SKINS.includes(skin)) return;
        if (state.cfg) state.cfg.ui_skin = skin;
        applySkin(skin);
        try {
          if (api() && typeof api().set_ui_skin === "function") {
            await api().set_ui_skin(skin);
          }
        } catch (_) {}
      });
    });

    document.querySelectorAll("#theme-seg button").forEach((btn) => {
      btn.addEventListener("click", async () => {
        const mode = btn.dataset.themeVal;
        state.cfg.ui_theme = mode;
        const res = await api().set_ui_theme(mode);
        applyTheme(mode, res?.sys_theme || state.meta?.sys_theme);
      });
    });

    document.querySelectorAll("#scale-seg button").forEach((btn) => {
      btn.addEventListener("click", async () => {
        const pct = Number(btn.dataset.scaleVal);
        state.cfg.ui_scale = pct;
        applyUiScale(pct);
        await api().set_ui_scale(pct);
      });
    });

    $("sw-autostart").addEventListener("click", async () => {
      const next = $("sw-autostart").getAttribute("aria-checked") !== "true";
      const res = await api().set_autostart(next);
      setSwitch($("sw-autostart"), !!res?.autostart);
      if (res && res.ok) toast(next ? "Đã bật khởi động cùng Windows." : "Đã tắt khởi động cùng Windows.");
      else toast(res?.error || "Cần quyền quản trị để đổi thiết lập này.", true);
    });

    $("sw-close-tray").addEventListener("click", async () => {
      const next = $("sw-close-tray").getAttribute("aria-checked") !== "true";
      state.cfg.close_to_tray = next;
      setSwitch($("sw-close-tray"), next);
      await api().set_close_to_tray(next);
    });

    const doRescan = async () => {
      await api().rescan_all();
      toast("Đang quét lại toàn bộ thiết bị...");
    };
    $("btn-home-rescan").addEventListener("click", doRescan);
    $("btn-set-rescan").addEventListener("click", () => {
      pop.classList.add("hidden");
      gear.classList.remove("active");
      doRescan();
    });
    $("btn-set-tray").addEventListener("click", () => {
      pop.classList.add("hidden");
      gear.classList.remove("active");
      api().hide_to_tray();
    });
    $("btn-set-quit").addEventListener("click", () => api().quit_app());

    $("btn-set-logs").addEventListener("click", async () => {
      pop.classList.add("hidden");
      gear.classList.remove("active");
      const res = await api().get_logs();
      $("logs-pre").textContent = (res?.logs || []).join("\n") || "(Chưa có nhật ký)";
      $("logs-modal").classList.remove("hidden");
    });
    $("btn-close-logs").addEventListener("click", () => $("logs-modal").classList.add("hidden"));
    $("logs-modal").addEventListener("click", (e) => {
      if (e.target === $("logs-modal")) $("logs-modal").classList.add("hidden");
    });

    // Main LCD controls (preview-only until Áp dụng!)
    const setMbMode = (m) => {
      state.mbDraft.mode = m;
      api().mb_lcd_set_draft({ mode: m });
      markMbDraftDirty(true);
      renderMbLcdPanel();
      refreshMbLcdPreview(true);
    };
    document.querySelectorAll("#mb-lcd-modes button").forEach((btn) => {
      btn.addEventListener("click", () => setMbMode(Number(btn.dataset.mbMode)));
    });
    $("mb-power-sw").addEventListener("click", () => {
      const off = Number(state.mbDraft.mode) === 0;
      setMbMode(off ? Number(state.mbLastMode || 4) : 0);
    });

    $("mb-brightness").addEventListener("input", (e) => {
      state.cfg.brightness = Number(e.target.value);
      $("mb-brightness-val").textContent = `${state.cfg.brightness}%`;
      markMbDraftDirty(true);
    });

    $("mb-standby-sw").addEventListener("click", () => {
      state.cfg.standby_wallpaper = !state.cfg.standby_wallpaper;
      setSwitch($("mb-standby-sw"), state.cfg.standby_wallpaper);
      $("mb-standby-txt").textContent = state.cfg.standby_wallpaper ? "Giữ hình nền" : "Tắt khi nghỉ";
      markMbDraftDirty(true);
    });

    $("btn-mb-lcd-apply").addEventListener("click", async () => {
      const payload = {
        mode: state.mbDraft.mode,
        mode_index: state.mbDraft.mode_index,
        brightness: state.cfg.brightness,
        standby_wallpaper: state.cfg.standby_wallpaper,
        live: state.cfg.live,
      };
      const res = await api().mb_lcd_apply(payload);
      if (res && res.ok) {
        state.cfg.mode = payload.mode;
        state.cfg.mode_index = payload.mode_index;
        markMbDraftDirty(false);
        toast("Đã áp dụng màn hình chính 5\".");
      } else {
        toast(res?.error || "Không áp dụng được màn hình chính.", true);
      }
    });

    // Main LED actions
    document.querySelectorAll("#mb-led-sync-seg button").forEach((b) => {
      b.addEventListener("click", () => {
        state.cfg.mb_led.sync = b.dataset.sync === "1";
        api().mb_led_save({ sync: state.cfg.mb_led.sync }); dockSetDirty("mb-sub-led", true);
        renderMbLedPanel();
        renderBoardPins();
      });
    });
    $("btn-mb-led-apply").addEventListener("click", async () => {
      const res = await api().mb_led_apply();
      if (res && res.ok) toast(state.cfg && state.cfg.ram_led ? "Đã áp dụng đèn ARGB & LED RAM." : "Đã áp dụng đèn ARGB Mainboard.");
      else toast(res?.error || "Không áp dụng được đèn ARGB.", true);
    });
    $("btn-mb-led-off").addEventListener("click", async () => {
      const res = await api().mb_led_all_off();
      if (res && res.ok) {
        state.cfg.mb_led = res.mb_led;
        if (res.ram_led) state.cfg.ram_led = res.ram_led;
        renderMbLedPanel();
        renderBoardPins();
        dockSetDirty("mb-sub-led", true);
      } else {
        toast(res?.error || "Lỗi tắt đèn ARGB.", true);
      }
    });
    $("btn-mb-led-detect").addEventListener("click", async () => {
      const res = await api().mb_led_detect();
      if (res && res.ok) toast(`Đã kết nối bộ đèn ARGB (${res.n_argb} cổng).`);
      else toast(res?.error || "Không tìm thấy bộ điều khiển đèn main.", true);
      if (state.cfg && state.cfg.ram_led) loadRamLedInfo();
      loadLedPresets();
    });

    // Main Fan actions
    document.querySelectorAll("#mb-fan-presets button").forEach((b) => {
      b.addEventListener("click", async () => {
        const res = await api().mb_fan_apply_preset(b.dataset.preset, null);
        if (res && res.ok) {
          state.cfg.mb_fan = res.mb_fan;
          renderMbFanPanel();
          dockSetDirty("mb-sub-fan", true);
        }
      });
    });
    $("chk-fan-hide-zero").addEventListener("change", (e) => {
      state.cfg.mb_fan.hide_zero = e.target.checked;
      api().mb_fan_save({ hide_zero: e.target.checked });
      renderMbFanPanel();
      renderBoardPins();
    });
    $("chk-fan-restore-exit").addEventListener("change", (e) => {
      state.cfg.mb_fan.restore_on_exit = e.target.checked;
      api().mb_fan_save({ restore_on_exit: e.target.checked });
    });
    $("btn-fan-redetect").addEventListener("click", async () => {
      await api().mb_fan_redetect();
      if (waterHasCfg()) waterFetchInfo();
      toast("Đang quét lại cảm biến quạt...");
    });
    $("btn-fan-restore-all").addEventListener("click", async () => {
      const res = await api().mb_fan_restore_all();
      if (res && res.ok) {
        state.cfg.mb_fan = res.mb_fan;
        renderMbFanPanel();
        dockSetDirty("mb-sub-fan", true);
      }
    });
    // SSD
    $("ssd-alert-sw").addEventListener("click", () => {
      const sc = state.cfg.ssd;
      sc.alert_on = !sc.alert_on;
      setSwitch($("ssd-alert-sw"), sc.alert_on);
      api().ssd_save({ alert_on: sc.alert_on });
    });
    $("ssd-alert-c").addEventListener("change", (e) => {
      const sc = state.cfg.ssd;
      sc.alert_c = Math.max(40, Math.min(95, Number(e.target.value) || 70));
      e.target.value = sc.alert_c;
      api().ssd_save({ alert_c: sc.alert_c });
      renderSsdData(state.tel && state.tel.ssd);
    });
    $("btn-ssd-rescan").addEventListener("click", async () => {
      state.ssdWatching = null;
      $("ssd-drives").dataset.sig = "";
      ssdWatch(true);
      toast("Đang quét lại ổ cứng...");
    });
    $("btn-ssd-apply").addEventListener("click", async () => {
      const res = await api().ssd_apply();
      if (res && res.ok) toast("Đã áp dụng cài đặt SSD.");
      else toast(res?.error || "Lỗi áp dụng cài đặt SSD.", true);
    });
    document.querySelectorAll("#mb-sub-ssd [data-goto]").forEach((b) => b.addEventListener("click", () => {
      const [v, sub] = b.dataset.goto.split(":");
      navigate(v, sub);
    }));

    $("btn-fan-apply").addEventListener("click", async () => {
      const res = await api().mb_fan_apply_all();
      if (res && res.ok) {
        toast(waterHasCfg() ? "Đã áp dụng cấu hình quạt, bơm & nước làm mát." : "Đã áp dụng cấu hình quạt & bơm.");
      } else if (res && res.error) {
        dockSetDirty("mb-sub-fan", true);
        toast(res.error, true);
      }
    });

    // TURZX 5.2" screen & builder controls
    bindTurzxEvents();
    // OTA Update controls
    bindOtaEvents();
  }

  function startPolling() {
    if (state.pollTimer) clearInterval(state.pollTimer);
    let inFlight = false;   // v2.3.4: lần poll trước chưa xong (Python bận) thì bỏ lượt, không dồn hàng đợi
    state.pollTimer = setInterval(async () => {
      if (inFlight || state.hidden || document.hidden || !state.ready) return;
      inFlight = true;
      try {
        const tel = await api().poll();
        applyTelemetry(tel);
      } catch (_) {
      } finally {
        inFlight = false;
      }
    }, 1000);
  }

  // Expose hibernate hook for Python Mode 1 Tray Hide/Show
  window.__astryxSetHidden = function (isHidden) {
    state.hidden = !!isHidden;
    state.ssdWatching = isHidden ? false : null;   // backend tự ngừng khi ẩn; hiện lại thì báo lại
    if (state.hidden) {
      turzxStopAutoPreview();
      waterStopPoll();
    }
    if (!state.hidden && state.ready) ssdWatch(state.view === "mb" && state.mbSub === "ssd");
    if (!state.hidden && state.ready) {
      try { api().ui_state(state.view, state.view === "mb" ? state.mbSub : state.view === "gpu" ? state.gpuSub : ""); } catch (_) {}
    }
    if (!state.hidden && state.ready) {
      api().poll().then(applyTelemetry).catch(() => {});
      refreshMbLcdPreview(true);
      refreshGpuHero(true);
      if (state.view === "mb" && state.mbSub === "fan" && waterHasCfg()) {
        waterEnter();
      }
      if (state.view === "turzx" && turzxHasCfg()) {
        turzxFetchPreview(true);
        turzxStartAutoPreview();
      }
    }
  };

  let initBusy = false, staticBound = false, initFails = 0;

  // Dong cau hinh trang chu, dung tu rig (rig.json + do tu dong)
  function renderRigLine(rig) {
    const items = (rig && rig.items) || [];
    const findItem = (k) => (items.find((x) => x[0] === k) || []);
    const cpuShort = (findItem("CPU")[1] || "").replace(/^(AMD|Intel)\s+/i, "").toUpperCase() || "RYZEN 9 9950X3D";
    const mem = findItem("MEMORY");
    const memGb = (mem[1] || "").match(/\d+\s*GB/i);
    const memType = (mem[2] || "").match(/DDR\d/i);
    const memShort = memGb ? `${memGb[0].toUpperCase()} ${memType ? memType[0].toUpperCase() : "DDR5"}` : "32 GB DDR5";
    const dispShort = findItem("DISPLAY")[1] || '27" QHD 280 Hz';
    const el = $("home-rig-line");
    if (el) el.textContent = `${cpuShort} · ${memShort} · ${dispShort}`;
  }

  async function init() {
    if (state.ready || initBusy) return;
    initBusy = true;
    if (!staticBound) {
      staticBound = true;
      bindStaticEvents();
      setupApplyDocks();
    }
    try {
      const data = await api().bootstrap();
      state.meta = data;
      state.cfg = data.cfg;
      vgaCtl.lastSaved = vgaCloneCfg(vgaEnsureCfg());
      state.mbDraft = Object.assign({}, data.mb_draft);

      renderRigLine(data.rig);
      // Backend do cau hinh bang WMI o luong nen; lay lai sau vai giay
      [4000, 15000].forEach((ms) => setTimeout(async () => {
        try { renderRigLine(await api().rig_info()); } catch (_) { /* API cu */ }
      }, ms));

      applySkin(state.cfg.ui_skin || "rog");
      applyTheme(state.cfg.ui_theme || "system", data.sys_theme);
      applyUiScale(state.cfg.ui_scale || 100);
      setSwitch($("sw-autostart"), !!data.autostart);
      setSwitch($("sw-close-tray"), state.cfg.close_to_tray !== false);

      state.ready = true;
      applyTelemetry(data.telemetry);
      otaRefreshInfo();
      vgaLoadInfo();
      navigate("home");
      startPolling();
    } catch (e) {
      // v2.3.4: không bỏ cuộc sau 1 lần lỗi — thử lại (trước đây lỗi 1 lần là giao diện đứng luôn)
      initFails += 1;
      console.error("Astryx init error:", e);
      if (initFails === 6) toast("Không khởi tạo được giao diện Astryx, đang thử lại…", true);
    } finally {
      initBusy = false;
    }
  }

  // v2.3.4: sửa lỗi "lâu lâu mở app bị treo". pywebview tạo sẵn window.pywebview.api = {} RỖNG
  // rồi mới gắn các hàm + bắn 'pywebviewready'. Nếu app.js chạy đúng lúc giữa 2 bước đó thì
  // init() gọi bootstrap() chưa tồn tại -> lỗi -> không bao giờ init lại. Giờ chỉ init khi đã có
  // hàm bootstrap, nghe cả sự kiện lẫn kiểm tra định kỳ, lỗi thì thử lại.
  function apiReady() {
    return !!(window.pywebview && window.pywebview.api && typeof window.pywebview.api.bootstrap === "function");
  }
  function tryInit() {
    if (state.ready) return;
    if (apiReady()) init();
  }
  window.addEventListener("pywebviewready", tryInit);
  const initTimer = setInterval(() => {
    if (state.ready) { clearInterval(initTimer); return; }
    tryInit();
  }, 400);
  tryInit();
})();
