/* =========================================================================
   GLACIS v2.3.1 — Sovereign Liquid Glass Frontend Controller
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
    view: "home",          // 'home' | 'mb' | 'gpu'
    mbSub: "lcd",          // 'lcd' | 'led' | 'fan'
    gpuSub: "lcd",         // 'lcd' | 'led'
    gpuAngle: "side",      // 'side' | 'front' | 'back'
    gpuLedZone: 0,         // 0..4
    cfg: null,
    meta: null,
    tel: null,
    sensors: [],           // cached scanned sensors list
    mbDraft: null,         // preview draft for Main 5" LCD
    mbDirty: false,
    pollTimer: null,
    previewTick: 0,
    lastMbLcdKey: "",
    lastGpuHeroKey: "",
    activeDrag: false,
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

  // ---------------------------------------------------------------- Theme --
  function applyTheme(mode, sysTheme) {
    const eff = mode === "system" ? (sysTheme || "dark") : mode;
    const effTheme = eff === "light" ? "light" : "dark";
    document.documentElement.setAttribute("data-theme", effTheme);
    if (state.lastIconTheme !== effTheme) {   // icon taskbar/khay đổi theo theme
      state.lastIconTheme = effTheme;
      try { if (api() && api().notify_theme) api().notify_theme(effTheme); } catch (_) {}
    }
    document.querySelectorAll("#theme-seg button").forEach((btn) => {
      btn.classList.toggle("active", btn.dataset.themeVal === mode);
    });
  }

  // -------------------------------------------------------------- UI scale --
  function applyUiScale(pct) {
    const v = [100, 125, 150].includes(Number(pct)) ? Number(pct) : 100;
    document.documentElement.style.zoom = v === 100 ? "" : String(v / 100);
    document.querySelectorAll("#scale-seg button").forEach((btn) => {
      btn.classList.toggle("active", Number(btn.dataset.scaleVal) === v);
    });
  }

  // ------------------------------------------------------------ Navigation --
  function navigate(view, sub) {
    state.view = view;
    if (view === "mb" && sub) state.mbSub = sub;
    if (view === "gpu" && sub) state.gpuSub = sub;

    ssdWatch(view === "mb" && state.mbSub === "ssd");
    try { api().ui_state(view, view === "mb" ? state.mbSub : view === "gpu" ? state.gpuSub : ""); } catch (_) {}
    $("view-home").classList.toggle("hidden", view !== "home");
    $("view-mb").classList.toggle("hidden", view !== "mb");
    $("view-gpu").classList.toggle("hidden", view !== "gpu");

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
      renderBoardPins();
      refreshMbLcdPreview(true);
    } else if (view === "gpu") {
      $("crumb-dot").className = "dot dot-champagne";
      $("crumb-title").textContent = "ROG Astral RTX 5080";
      $("swap-dot").className = "dot dot-garnet";
      $("swap-label").textContent = "X870E Glacial";
      renderSubnav("gpu-subnav", [
        { id: "lcd", label: "Màn Edge View", dot: "dot-champagne" },
        { id: "led", label: "LED", dot: "dot-champagne" },
      ], state.gpuSub, (id) => navigate("gpu", id));

      $("gpu-sub-lcd").classList.toggle("hidden", state.gpuSub !== "lcd");
      $("gpu-sub-led").classList.toggle("hidden", state.gpuSub !== "led");

      if (state.gpuSub === "lcd") {
        state.gpuAngle = "side";
      } else {
        autoAngleForGpuZone(state.gpuLedZone);
      }
      renderGpuAngleButtons();
      renderGpuWorkspace();
      refreshGpuHero(true);
    } else {
      refreshMbLcdPreview(true);
      refreshGpuHero(true);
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

    // Home 6-channel console
    const mapRow = (key, dotId, subId, txtId, okWord = "Hoạt động") => {
      const info = st[key] || { ok: false, sub: "--" };
      $(dotId).className = "dot " + (info.ok ? "dot-emerald" : "dot-muted");
      $(subId).textContent = info.sub || "--";
      const tEl = $(txtId);
      tEl.textContent = info.ok ? okWord : "Chưa kết nối";
      tEl.classList.toggle("offline", !info.ok);
    };
    mapRow("mb_lcd", "st-dot-mb-lcd", "st-sub-mb-lcd", "st-txt-mb-lcd");
    mapRow("mb_led", "st-dot-mb-led", "st-sub-mb-led", "st-txt-mb-led");
    mapRow("mb_fan", "st-dot-mb-fan", "st-sub-mb-fan", "st-txt-mb-fan");
    mapRow("vga_lcd", "st-dot-vga-lcd", "st-sub-vga-lcd", "st-txt-vga-lcd");
    mapRow("vga_led", "st-dot-vga-led", "st-sub-vga-led", "st-txt-vga-led");
    mapRow("vga_sensor", "st-dot-vga-sensor", "st-sub-vga-sensor", "st-txt-vga-sensor", "Trực tiếp");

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

    // Update Main Fan live cards / curve marker (if not actively dragging a curve node)
    if (state.view === "mb" && !state.activeDrag) {
      if (state.mbSub === "fan") {
        updateFanLiveNumbers();
        renderBoardPins();
      }
    }

    // GPU Vitrine Telemetry
    $("gpu-t-temp").textContent = fmtDeg(tel.gpu_temp);
    $("gpu-t-pwr").textContent = tel.gpu_power != null ? `${tel.gpu_power} W` : "-- W";
    $("gpu-t-clk").textContent = tel.gpu_clock != null ? `${tel.gpu_clock}` : "--";
    $("gpu-mini-metrics").textContent =
      `Usage ${tel.gpu_usage != null ? tel.gpu_usage + "%" : "--%"} · ` +
      `VRAM ${tel.gpu_vram != null ? tel.gpu_vram + "%" : "--%"} · ` +
      `Fan ${tel.gpu_fan != null ? tel.gpu_fan + " RPM" : "-- RPM"}`;

    $("gpu-feed-summary").textContent =
      `${tel.gpu_temp != null ? tel.gpu_temp + "°C" : "--°C"} · ` +
      `${tel.gpu_usage != null ? tel.gpu_usage + "%" : "--%"} · ` +
      `${tel.gpu_clock != null ? tel.gpu_clock + " MHz" : "-- MHz"} · ` +
      `${tel.gpu_power != null ? tel.gpu_power + " W" : "-- W"} · ` +
      `VRAM ${tel.gpu_vram != null ? tel.gpu_vram + "%" : "--%"}`;

    const gd = state.gpuDraft || {};
    setSwitch($("sw-gpu-feed"), gd.feed !== undefined ? gd.feed : !!tel.vga_feed_running);
    const gpuOn = gd.power !== undefined ? gd.power : !!tel.vga_lcd_on;
    setSwitch($("sw-gpu-lcd-power"), gpuOn);
    $("gpu-power-txt").textContent = gpuOn ? "BẬT" : "TẮT";

    // Upload progress bars
    const up = tel.upload || {};
    const gpuUpWrap = $("gpu-upload-wrap");
    if (up.target === "vga" && (up.active || up.pct > 0)) {
      gpuUpWrap.classList.remove("hidden");
      $("gpu-upload-msg").textContent = up.msg || "Đang nạp...";
      const pct = Math.round((up.pct || 0) * 100);
      $("gpu-upload-pct").textContent = `${pct}%`;
      $("gpu-upload-fill").style.width = `${pct}%`;
    } else {
      gpuUpWrap.classList.add("hidden");
    }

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
        refreshGpuHero(false);
      }
    } else if (state.view === "mb") {
      const dm = state.mbDraft ? state.mbDraft.mode : 4;
      if (dm === 4 || dm === 3) {
        refreshMbLcdPreview(false);
      }
    } else if (state.view === "gpu" && state.gpuAngle === "side") {
      if (state.previewTick % 2 === 0) {
        refreshGpuHero(false);
      }
    }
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
    const ts = Date.now();
    if (state.view === "home") {
      swapImg($("home-gpu-img"), `/api/preview/vga_hero?view=side&sel=none&w=${Math.min(1400, Math.round(820 * (window.devicePixelRatio || 1)))}&t=${ts}`);
      return;
    }
    if (state.view === "gpu") {
      let sel = "none";
      if (state.gpuSub === "lcd") {
        sel = "lcd";
      } else {
        const gc = state.cfg.gpu;
        sel = gc.rgb_sync ? "none" : `led${state.gpuLedZone}`;
      }
      // v2.3.2: hình card tô màu theo LED -> đổi màu thì vẽ lại
      const gcl = state.cfg.gpu || {};
      const ledSig = JSON.stringify([gcl.rgb_sync, gcl.rgb_mode, (gcl.rgb_colors || [])[0],
        (gcl.rgb_zones || []).map((z) => [z.off, z.mode, (z.colors || [])[0]])]);
      const key = `${state.gpuAngle}:${sel}:${ledSig}`;
      if (!force && state.gpuAngle !== "side" && key === state.lastGpuHeroKey) return;
      const changed = key !== state.lastGpuHeroKey;
      state.lastGpuHeroKey = key;
      (changed ? swapImgFade : swapImg)($("gpu-hero-img"), `/api/preview/vga_hero?view=${state.gpuAngle}&sel=${sel}&w=${Math.min(1400, Math.round(820 * (window.devicePixelRatio || 1)))}&t=${ts}`);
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
  const RAM_COLORS = ["#EE2456", "#7FB2FF", "#D49B5E", "#2fbf8a"];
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
      <defs><linearGradient id="ssdg" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#EE2456" stop-opacity=".28"/><stop offset="1" stop-color="#EE2456" stop-opacity="0"/></linearGradient></defs>
      <line x1="0" x2="${W}" y1="${y(thr).toFixed(1)}" y2="${y(thr).toFixed(1)}" stroke="#D49B5E" stroke-dasharray="4 4" opacity=".85"/>
      <text x="${W - 4}" y="${(y(thr) - 5).toFixed(1)}" text-anchor="end" font-size="10" fill="#D49B5E">Cảnh báo ${thr}°C</text>
      <path d="${d} L ${W} ${H} L ${x0} ${H} Z" fill="url(#ssdg)"/>
      <path d="${d}" fill="none" stroke="#EE2456" stroke-width="1.8" stroke-linejoin="round"/>
      <circle cx="${W}" cy="${y(last).toFixed(1)}" r="3.5" fill="#EE2456"/>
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
    "gpu-sub-lcd": "btn-gpu-lcd-apply",
    "gpu-sub-led": "btn-gpu-led-apply",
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
      Object.entries(DOCK_APPLY).forEach(([k, bid]) => {
        const b = $(bid);
        if (b && b.parentElement === dock.querySelector(".ad-btns")) b.classList.toggle("hidden", k !== sid);
      });
      const h2 = sub && sub.querySelector("h2");
      dock.querySelector(".ad-title").textContent = h2 ? h2.textContent.trim() : "";
      const dirty = !!dockDirty[sid];
      const readOnly = sid && !DOCK_APPLY[sid];
      dock.classList.toggle("is-dirty", dirty && !readOnly);
      dock.classList.toggle("is-readonly", !!readOnly);
      dock.querySelector(".ad-state").textContent = readOnly ? "Tab chỉ xem, không có gì cần áp dụng" : dirty ? "Có thay đổi chưa áp dụng" : "Chưa có thay đổi";
    });
  }
  function setupApplyDocks() {
    ["mb-workspace", "gpu-workspace"].forEach((wsId) => {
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
        b.addEventListener("click", () => { if (sub.id !== "mb-sub-lcd") dockSetDirty(sub.id, false); });
        if (sub.id === "mb-sub-lcd") return; // LCD main đã có theo dõi nháp riêng
        const mark = (e) => { if (!(e && e.target && e.target.closest && e.target.closest("[data-nodirty], #sw-gpu-lcd-power, #sw-gpu-feed"))) dockSetDirty(sub.id, true); };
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
  function renderMbLedPanel() {
    const m = state.cfg.mb_led;
    const sync = !!m.sync;
    document.querySelectorAll("#mb-led-sync-seg button").forEach((b) => {
      b.classList.toggle("active", (b.dataset.sync === "1") === sync);
    });

    const grid = $("mb-led-ports");
    grid.innerHTML = "";
    (state.meta.mb_ports || []).forEach((metaP) => {
      const pid = metaP.id;
      const p = m.ports[pid];
      const effColor = sync ? m.all.color : p.color;
      const effMode = sync ? m.all.mode : p.mode;
      const isOff = !!p.off;

      const card = document.createElement("div");
      card.className = "port-card" + (!sync && m.sel === pid ? " selected" : "");
      card.innerHTML = `
        <div class="port-meta">
          <span class="color-bead" style="background:${isOff ? "transparent" : effColor}"></span>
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
        await api().mb_led_identify(pid);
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
    const effMeta = (state.meta.mb_effects || []).find((x) => x.name === target.mode) || { has_color: true };
    const isTemp = target.mode === "Theo nhiệt độ";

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
        ${(!isTemp && effMeta.has_color) ? `
          <div class="field-block span-2">
            <span class="field-label">Màu sắc</span>
            <div class="swatch-row">
              <input class="color-input" id="col-mbled" type="color" value="${esc(target.color || "#ff0050")}" />
              ${SWATCHES.map((sw) => `<button type="button" class="swatch-btn" data-sw="${sw}" style="background:${sw}" title="${sw}"></button>`).join("")}
            </div>
          </div>
        ` : ""}
        ${isTemp ? `
          <div class="field-block span-2">
            <span class="field-label">Dải màu theo nhiệt độ CPU (Mát → Ấm → Nóng)</span>
            <div class="inline-actions" style="margin-top:4px">
              <span class="muted-label">Mát:</span><input class="color-input" id="col-mbt-0" type="color" value="${esc(m.temp.colors[0])}" />
              <span class="muted-label">Ấm:</span><input class="color-input" id="col-mbt-1" type="color" value="${esc(m.temp.colors[1])}" />
              <span class="muted-label">Nóng:</span><input class="color-input" id="col-mbt-2" type="color" value="${esc(m.temp.colors[2])}" />
              <span class="muted-label" style="margin-left:10px">Từ</span>
              <input class="glass-input" id="inp-mbt-lo" type="number" style="width:62px" value="${m.temp.t_low}" />
              <span class="muted-label">đến</span>
              <input class="glass-input" id="inp-mbt-hi" type="number" style="width:62px" value="${m.temp.t_high}" />
              <span class="muted-label">°C</span>
            </div>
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
      [0, 1, 2].forEach((idx) => {
        ed.querySelector(`#col-mbt-${idx}`).addEventListener("change", (e) => {
          m.temp.colors[idx] = e.target.value;
          persistLed();
        });
      });
      ed.querySelector("#inp-mbt-lo").addEventListener("change", (e) => {
        m.temp.t_low = Number(e.target.value) || 40;
        persistLed();
      });
      ed.querySelector("#inp-mbt-hi").addEventListener("change", (e) => {
        m.temp.t_high = Number(e.target.value) || 80;
        persistLed();
      });
    }
  }

  // ------------------------- MB FAN -------------------------
  function getLiveTempForSource(source) {
    const t = state.tel || {};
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
        <div class="fan-card-sub" id="fan-sub-${cid}">${pct}% · ${esc(spot ? spot.where : "")}</div>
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
      mbody.innerHTML = `
        <div class="inline-actions" style="justify-content:space-between;margin-bottom:10px">
          <div class="inline-actions">
            <span class="muted-label">Theo nhiệt độ:</span>
            <div class="seg-trough seg-compact" id="fan-src-seg">
              ${(state.meta.fan_sources || []).map((s) => `<button type="button" data-src="${s.key}">${esc(s.label)}</button>`).join("")}
            </div>
          </div>
          <div class="inline-actions">
            <span class="muted-label">Trễ giảm:</span>
            <div class="seg-trough seg-compact" id="fan-hyst-seg">
              ${[2, 3, 5].map((h) => `<button type="button" data-hyst="${h}">${h}°C</button>`).join("")}
            </div>
          </div>
        </div>
        <div class="curve-stage" id="mb-full-curve"></div>
      `;
      mbody.querySelectorAll("#fan-src-seg button").forEach((b) => {
        b.classList.toggle("active", b.dataset.src === c.source);
        b.addEventListener("click", () => {
          c.source = b.dataset.src;
          api().mb_fan_save({ channels: { [cid]: { source: c.source } } }); dockSetDirty("mb-sub-fan", true);
          renderMbFanPanel();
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
    const tMin = 20, tMax = 100;
    const floor = chCfg.pump ? Number(chCfg.min_pct || 30) : 0;
    const pts = (chCfg.points || [[35, 30], [50, 45], [70, 72], [85, 100]]).map((p) => [Number(p[0]), Number(p[1])]);

    const xOf = (t) => padL + ((t - tMin) / (tMax - tMin)) * cw;
    const yOf = (p) => padT + (1 - p / 100) * ch;
    const tOf = (x) => Math.round(tMin + ((x - padL) / cw) * (tMax - tMin));
    const pOf = (y) => Math.round((1 - (y - padT) / ch) * 100);

    const build = () => {
      // Build smooth path extending flat to left & right edges
      const ext = [[tMin, pts[0][1]], ...pts, [tMax, pts[pts.length - 1][1]]];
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
      [20, 40, 60, 80, 100].forEach((t) => {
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
        const pillX = Math.max(padL + 52, Math.min(W - padR - 52, lx));
        const tail = Math.max(-38, Math.min(38, lx - pillX));
        liveHtml = `
          <line x1="${lx.toFixed(1)}" y1="${padT - 4}" x2="${lx.toFixed(1)}" y2="${padT + ch}" stroke="#1FD18B" stroke-width="1.4" stroke-dasharray="3 3" opacity="0.8"/>
          <circle cx="${lx.toFixed(1)}" cy="${ly.toFixed(1)}" r="5" fill="#1FD18B" stroke="var(--bg-base)" stroke-width="2"/>
          <g class="live-chip" transform="translate(${pillX.toFixed(1)}, 15)">
            <rect x="-50" y="-11" width="100" height="22" rx="11"/>
            <path class="lc-tail" d="M ${(tail - 4).toFixed(1)} 10.5 L ${tail.toFixed(1)} 15 L ${(tail + 4).toFixed(1)} 10.5 Z"/>
            <circle cx="-38" cy="0" r="3" fill="#1FD18B"/>
            <text class="lc-temp" x="-30" y="4">${Math.round(ct)}°C</text>
            <path class="lc-arrow" d="M 4 -3 L 7.5 0 L 4 3"/>
            <text class="lc-pct" x="42" y="4.2" text-anchor="end">${cp}%</text>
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
            <circle cx="${cx.toFixed(1)}" cy="${cy.toFixed(1)}" r="${interactive ? 7.5 : 5.5}" fill="var(--bg-base)" stroke="#EE2456" stroke-width="2.8" class="${interactive ? "curve-handle" : ""}" data-idx="${i}"/>
            ${interactive ? `<circle cx="${cx.toFixed(1)}" cy="${cy.toFixed(1)}" r="16" fill="transparent" class="curve-handle" data-idx="${i}"/>` : ""}
          </g>
        `;
      });

      return `
        <defs>
          <linearGradient id="${gid}" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stop-color="#EE2456" stop-opacity="0.28"/>
            <stop offset="100%" stop-color="#EE2456" stop-opacity="0.01"/>
          </linearGradient>
        </defs>
        ${gridHtml}
        <path d="${areaD}" fill="url(#${gid})"/>
        <path d="${lineD}" fill="none" stroke="#EE2456" stroke-width="2.8" stroke-linecap="round" stroke-linejoin="round"/>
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
          const minT = idx === 0 ? 20 : pts[idx - 1][0] + 2;
          const maxT = idx === pts.length - 1 ? 98 : pts[idx + 1][0] - 2;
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
        const col = p.off ? "#666C7E" : (m.sync ? m.all.color : p.color);
        const label = (p.label || pt.id.toUpperCase()).slice(0, 12);
        const tx = pt.side === "right" ? bx - 118 : bx + (pt.dx || 0) - 55;
        const ty = pt.side === "right" ? by - 14 + yOff : by - 58;

        const g = document.createElementNS("http://www.w3.org/2000/svg", "g");
        g.setAttribute("class", "pin-hit");
        g.innerHTML = wrapK(bx, by, `
          <line x1="${bx}" y1="${by}" x2="${tx + 55}" y2="${ty + 15}" stroke="${sel ? "#EE2456" : "rgba(255,255,255,0.45)"}" stroke-width="2" stroke-dasharray="4 3"/>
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
          <line x1="${bx}" y1="${by}" x2="${tx + pw / 2}" y2="${ty + 14}" stroke="${sel ? "#EE2456" : "rgba(255,255,255,0.45)"}" stroke-width="2" stroke-dasharray="4 3"/>
          <circle cx="${bx}" cy="${by}" r="${sel ? 13 : 9}" fill="#EE2456" fill-opacity="${sel ? 0.35 : 0.16}"/>
          <circle cx="${bx}" cy="${by}" r="${sel ? 7.5 : 5.5}" fill="${sel ? "#EE2456" : "#1FD18B"}" stroke="#FFFFFF" stroke-width="2"/>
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
  //  GPU AORUS WORKSPACE: LCD & LED
  // =========================================================================
  function autoAngleForGpuZone(zi) {
    if (zi === 3) state.gpuAngle = "side";
    else if (zi === 4) state.gpuAngle = "back";
    else state.gpuAngle = "front";
  }

  function renderGpuAngleButtons() {
    document.querySelectorAll("#gpu-angle-seg button").forEach((b) => {
      b.classList.toggle("active", b.dataset.angle === state.gpuAngle);
    });
  }

  function renderGpuQuickZones() {
    const gc = state.cfg.gpu;
    const box = $("gpu-quick-zones");
    const zs = gc.rgb_zones || [];
    const fansOn = zs.slice(0, 3).some((z) => !z.off);
    const edgeOn = zs[3] ? !zs[3].off : true;
    const backOn = zs[4] ? !zs[4].off : true;

    const groups = [
      { label: "Quạt trái · giữa · phải", idxs: [0, 1, 2], on: gc.rgb_sync ? true : fansOn },
      { label: "Logo & viền cạnh AORUS", idxs: [3], on: gc.rgb_sync ? true : edgeOn },
      { label: "Backplate", idxs: [4], on: gc.rgb_sync ? true : backOn },
    ];
    box.innerHTML = "";
    groups.forEach((gr) => {
      const row = document.createElement("div");
      row.className = "qz-row";
      row.innerHTML = `
        <span>${esc(gr.label)}</span>
        <button class="watch-switch sw-emerald" type="button" role="switch" aria-checked="${gr.on}"><span class="knob"></span></button>
      `;
      row.querySelector("button").addEventListener("click", async () => {
        gc.rgb_sync = false;
        const nextOn = !gr.on;
        gr.idxs.forEach((i) => {
          if (gc.rgb_zones[i]) gc.rgb_zones[i].off = !nextOn;
        });
        await api().vga_led_save({ rgb_sync: false, rgb_zones: gc.rgb_zones });
        dockSetDirty("gpu-sub-led", true);
        renderGpuQuickZones();
        if (state.gpuSub === "led") renderGpuLedPanel();
      });
      box.appendChild(row);
    });
  }

  function renderGpuWorkspace() {
    renderGpuQuickZones();
    if (state.gpuSub === "lcd") renderGpuLcdPanel();
    else renderGpuLedPanel();
  }

  // ------------------------- GPU LCD -------------------------
  function renderGpuLcdPanel() {
    const gc = state.cfg.gpu;
    const curMode = Number(gc.lcd_mode || 0);

    const grid = $("gpu-lcd-tiles");
    grid.innerHTML = "";
    (state.meta.vga_lcd_modes || []).forEach((m) => {
      const b = document.createElement("button");
      b.type = "button";
      b.className = "vga-tile" + (m.id === curMode ? " active" : "");
      b.innerHTML = `
        <div class="vga-tile-frame"><img src="/api/thumb/vga/${m.id}" alt="${esc(m.short)}" /></div>
        <span class="vga-tile-name">${esc(m.short)}</span>
      `;
      b.addEventListener("click", async () => {
        gc.lcd_mode = m.id;
        await api().vga_lcd_save({ lcd_mode: m.id, override: null });
        dockSetDirty("gpu-sub-lcd", true);
        renderGpuLcdPanel();
        refreshGpuHero(true);
      });
      grid.appendChild(b);
    });

    const ctx = $("gpu-lcd-context");
    ctx.innerHTML = "";

    if (curMode <= 2) {
      // Faith 1-3: Overlay toggles + interval
      const mask = Number(gc.dash_mask || 0);
      ctx.innerHTML = `
        <div class="panel-head-row" style="margin-bottom:6px">
          <span class="micro-label">TUỲ CHỈNH FAITH ${curMode + 1} &nbsp;&middot;&nbsp; OVERLAY THÔNG SỐ</span>
          <div class="inline-actions">
            <span class="muted-label">Đổi mục mỗi</span>
            <input class="glass-input" id="inp-gpu-dash-iv" type="number" min="1" max="30" style="width:56px" value="${gc.dash_interval || 3}" />
            <span class="muted-label">giây</span>
          </div>
        </div>
        <div class="overlay-grid" id="gpu-ov-grid"></div>
      `;
      const og = ctx.querySelector("#gpu-ov-grid");
      (state.meta.vga_dash_elements || []).forEach((el) => {
        const active = !!(mask & (1 << el.bit));
        const p = document.createElement("button");
        p.type = "button";
        p.className = "ov-pill" + (active ? " active" : "");
        p.textContent = el.label;
        p.addEventListener("click", () => {
          gc.dash_mask = active ? (gc.dash_mask & ~(1 << el.bit)) : (gc.dash_mask | (1 << el.bit));
          api().vga_lcd_save({ dash_mask: gc.dash_mask }); dockSetDirty("gpu-sub-lcd", true);
          renderGpuLcdPanel();
          refreshGpuHero(true);
        });
        og.appendChild(p);
      });
      ctx.querySelector("#inp-gpu-dash-iv").addEventListener("change", (e) => {
        gc.dash_interval = Math.max(1, Math.min(30, Number(e.target.value) || 3));
        api().vga_lcd_save({ dash_interval: gc.dash_interval }); dockSetDirty("gpu-sub-lcd", true);
      });
    } else if (curMode === 3) {
      // Static Image upload
      ctx.innerHTML = `
        <div class="upload-box" style="margin-top:0">
          <div class="micro-label">NẠP ẢNH TĨNH LÊN MÀN EDGE VIEW (320 &times; 170)</div>
          <div class="upload-row">
            <button class="glass-pill pill-sm" id="btn-gpu-pick-img" type="button">Chọn ảnh...</button>
            <span class="file-chip" id="gpu-img-name">${esc(gc.image ? gc.image.split(/[\\/]/).pop() : "Chưa chọn ảnh")}</span>
            <select class="glass-select" id="sel-gpu-fit">
              <option value="cover">Cắt vừa màn</option>
              <option value="fit">Giữ toàn ảnh</option>
              <option value="stretch">Kéo giãn</option>
            </select>
            <button class="btn-garnet" id="btn-gpu-up-img" type="button" style="padding:7px 18px">Nạp lên card</button>
          </div>
        </div>
      `;
      ctx.querySelector("#sel-gpu-fit").value = gc.fit || "cover";
      ctx.querySelector("#btn-gpu-pick-img").addEventListener("click", async () => {
        const res = await api().vga_lcd_pick_file("image");
        if (res && res.ok) {
          gc.image = res.path;
          ctx.querySelector("#gpu-img-name").textContent = res.name;
          refreshGpuHero(true);
        }
      });
      ctx.querySelector("#btn-gpu-up-img").addEventListener("click", async () => {
        gc.fit = ctx.querySelector("#sel-gpu-fit").value;
        const res = await api().vga_lcd_upload("image", { path: gc.image, fit: gc.fit });
        if (res && res.ok) toast("Đang nạp ảnh tĩnh lên card...");
        else toast(res?.error || "Lỗi nạp ảnh.", true);
      });
    } else if (curMode === 4) {
      // Text upload
      ctx.innerHTML = `
        <div class="upload-box" style="margin-top:0">
          <div class="micro-label">HIỂN THỊ CHỮ TRÊN MÀN EDGE VIEW</div>
          <div class="upload-row">
            <input class="glass-input" id="inp-gpu-txt" type="text" style="flex:1" value="${esc(gc.text || "GLACIS")}" />
            <span class="muted-label">Cỡ chữ:</span>
            <input class="glass-input" id="inp-gpu-ts" type="number" min="16" max="72" style="width:62px" value="${gc.text_size || 40}" />
            <label class="check-pill"><input type="checkbox" id="chk-gpu-rb" ${gc.rainbow ? "checked" : ""} /><span>Cầu vồng</span></label>
            <button class="btn-garnet" id="btn-gpu-up-txt" type="button" style="padding:7px 18px">Nạp chữ</button>
          </div>
        </div>
      `;
      const syncTxt = () => {
        gc.text = ctx.querySelector("#inp-gpu-txt").value;
        gc.text_size = Number(ctx.querySelector("#inp-gpu-ts").value) || 40;
        gc.rainbow = ctx.querySelector("#chk-gpu-rb").checked;
        api().vga_lcd_save({ text: gc.text, text_size: gc.text_size, rainbow: gc.rainbow, override: "text" }); dockSetDirty("gpu-sub-lcd", true);
        refreshGpuHero(true);
      };
      ctx.querySelector("#inp-gpu-txt").addEventListener("change", syncTxt);
      ctx.querySelector("#inp-gpu-ts").addEventListener("change", syncTxt);
      ctx.querySelector("#chk-gpu-rb").addEventListener("change", syncTxt);
      ctx.querySelector("#btn-gpu-up-txt").addEventListener("click", async () => {
        syncTxt();
        const res = await api().vga_lcd_upload("text", { text: gc.text, text_size: gc.text_size, rainbow: gc.rainbow });
        if (res && res.ok) toast("Đang nạp chữ lên card...");
      });
    } else if (curMode === 5) {
      // GIF upload
      ctx.innerHTML = `
        <div class="upload-box" style="margin-top:0">
          <div class="micro-label">NẠP ẢNH ĐỘNG GIF LÊN MÀN EDGE VIEW</div>
          <div class="upload-row">
            <button class="glass-pill pill-sm" id="btn-gpu-pick-gif" type="button">Chọn GIF...</button>
            <span class="file-chip" id="gpu-gif-name">${esc(gc.gif ? gc.gif.split(/[\\/]/).pop() : "Chưa chọn GIF")}</span>
            <span class="muted-label">Khung tối đa:</span>
            <input class="glass-input" id="inp-gpu-gmax" type="number" min="20" max="256" style="width:68px" value="${gc.gif_max_frames || 120}" />
            <button class="btn-garnet" id="btn-gpu-up-gif" type="button" style="padding:7px 18px">Nạp GIF</button>
          </div>
        </div>
      `;
      ctx.querySelector("#btn-gpu-pick-gif").addEventListener("click", async () => {
        const res = await api().vga_lcd_pick_file("gif");
        if (res && res.ok) {
          gc.gif = res.path;
          ctx.querySelector("#gpu-gif-name").textContent = res.name;
          refreshGpuHero(true);
        }
      });
      ctx.querySelector("#btn-gpu-up-gif").addEventListener("click", async () => {
        gc.gif_max_frames = Number(ctx.querySelector("#inp-gpu-gmax").value) || 120;
        const res = await api().vga_lcd_upload("gif", { path: gc.gif, fit: gc.fit || "cover", gif_max_frames: gc.gif_max_frames });
        if (res && res.ok) toast("Đang nạp GIF lên card...");
        else toast(res?.error || "Lỗi nạp GIF.", true);
      });
    } else if (curMode === 6) {
      ctx.innerHTML = `<div class="title-hint" style="padding:8px 0">Chế độ hoạt hình Chibi nguyên bản của AORUS ICE.</div>`;
    } else if (curMode === 7) {
      // Carousel
      const activeSet = new Set(gc.carousel || [0, 3, 5]);
      ctx.innerHTML = `
        <div class="panel-head-row" style="margin-bottom:6px">
          <span class="micro-label">CHỌN CÁC CHẾ ĐỘ LUÂN PHIÊN</span>
          <div class="inline-actions">
            <span class="muted-label">Mỗi</span>
            <input class="glass-input" id="inp-gpu-car-iv" type="number" min="1" max="30" style="width:56px" value="${gc.carousel_interval || 5}" />
            <span class="muted-label">giây</span>
          </div>
        </div>
        <div class="overlay-grid" id="gpu-car-grid"></div>
      `;
      const cg = ctx.querySelector("#gpu-car-grid");
      (state.meta.vga_lcd_modes || []).slice(0, 7).forEach((m) => {
        const p = document.createElement("button");
        p.type = "button";
        p.className = "ov-pill" + (activeSet.has(m.id) ? " active" : "");
        p.textContent = m.short;
        p.addEventListener("click", () => {
          if (activeSet.has(m.id)) activeSet.delete(m.id);
          else activeSet.add(m.id);
          gc.carousel = Array.from(activeSet).sort((a, b) => a - b);
          api().vga_lcd_save({ carousel: gc.carousel }); dockSetDirty("gpu-sub-lcd", true);
          renderGpuLcdPanel();
        });
        cg.appendChild(p);
      });
      ctx.querySelector("#inp-gpu-car-iv").addEventListener("change", (e) => {
        gc.carousel_interval = Math.max(1, Math.min(30, Number(e.target.value) || 5));
        api().vga_lcd_save({ carousel_interval: gc.carousel_interval }); dockSetDirty("gpu-sub-lcd", true);
      });
    }
  }

  // ------------------------- GPU LED -------------------------
  function renderGpuLedPanel() {
    const gc = state.cfg.gpu;
    const sync = !!gc.rgb_sync;
    document.querySelectorAll("#gpu-led-sync-seg button").forEach((b) => {
      b.classList.toggle("active", (b.dataset.sync === "1") === sync);
    });

    const zList = $("gpu-led-zones");
    zList.innerHTML = "";
    (state.meta.vga_rgb_zones || []).forEach((zm) => {
      const z = gc.rgb_zones[zm.id] || { mode: gc.rgb_mode, colors: gc.rgb_colors, off: false };
      const isOn = sync ? true : !z.off;
      const row = document.createElement("div");
      row.className = "gpu-zone-row" + (!sync && state.gpuLedZone === zm.id ? " selected" : "") + (sync ? " disabled" : "");
      row.innerHTML = `
        <div style="display:flex;align-items:center;gap:9px;min-width:0">
          <span class="color-bead" style="background:${isOn ? ((sync ? gc.rgb_colors[0] : z.colors[0]) || "#fff") : "transparent"}"></span>
          <span style="font-weight:600;font-size:12.5px">${zm.id + 1}. ${esc(zm.name)}</span>
        </div>
        <div style="display:flex;align-items:center;gap:8px">
          <span class="gz-state-txt ${isOn ? "on" : "off"}">${isOn ? "Đang bật" : "Đang tắt"}</span>
          <button class="watch-switch sw-emerald btn-gz-sw" type="button" role="switch" aria-checked="${isOn}"><span class="knob"></span></button>
        </div>
      `;
      row.addEventListener("click", (e) => {
        if (e.target.closest("button")) return;
        if (gc.rgb_sync) gc.rgb_sync = false;
        state.gpuLedZone = zm.id;
        autoAngleForGpuZone(zm.id);
        renderGpuAngleButtons();
        api().vga_led_save({ rgb_sync: false }); dockSetDirty("gpu-sub-led", true);
        renderGpuLedPanel();
        refreshGpuHero(true);
      });
      row.querySelector(".btn-gz-sw").addEventListener("click", async () => {
        gc.rgb_sync = false;
        z.off = !z.off;
        await api().vga_led_save({ rgb_sync: false, rgb_zones: gc.rgb_zones }); dockSetDirty("gpu-sub-led", true);
        renderGpuQuickZones();
        renderGpuLedPanel();
      });
      zList.appendChild(row);
    });

    // Right: Selected Zone or Sync Editor
    const ed = $("gpu-led-editor");
    const cur = sync
      ? { mode: gc.rgb_mode, colors: gc.rgb_colors, speed: gc.rgb_speed, brightness: gc.rgb_brightness }
      : gc.rgb_zones[state.gpuLedZone];
    const isMulti = (state.meta.vga_rgb_multi || []).includes(cur.mode);
    const isTemp = cur.mode === "Theo nhiệt độ";
    const zoneTitle = sync ? "Đồng bộ toàn bộ 5 vùng" : (state.meta.vga_rgb_zones[state.gpuLedZone]?.name || "");

    const persistGpuLed = () => {
      if (sync) {
        gc.rgb_mode = cur.mode;
        gc.rgb_colors = cur.colors;
        gc.rgb_speed = cur.speed;
        gc.rgb_brightness = cur.brightness;
      }
      api().vga_led_save({
        rgb_sync: gc.rgb_sync,
        rgb_mode: gc.rgb_mode,
        rgb_colors: gc.rgb_colors,
        rgb_speed: gc.rgb_speed,
        rgb_brightness: gc.rgb_brightness,
        rgb_zones: gc.rgb_zones,
        temp_led: gc.temp_led,
      }); dockSetDirty("gpu-sub-led", true);
    };

    ed.innerHTML = `
      <div class="panel-head-row" style="margin-bottom:10px">
        <span class="micro-label">${esc(zoneTitle)}</span>
        ${!sync ? `<button class="glass-pill pill-sm" id="btn-gpu-flash-zone" type="button">Nháy thử vùng này</button>` : ""}
      </div>
      <div class="editor-grid">
        <div class="field-block span-2">
          <span class="field-label">Hiệu ứng</span>
          <select class="glass-select" id="sel-gpu-led-mode"></select>
        </div>

        <div class="field-block">
          <span class="field-label">Tốc độ (${cur.speed}/6)</span>
          <div class="leica-track" style="padding-bottom:4px">
            <input type="range" id="rng-gpu-spd" min="1" max="6" value="${cur.speed}" />
          </div>
        </div>

        <div class="field-block">
          <span class="field-label">Độ sáng (${cur.brightness}/10)</span>
          <div class="leica-track" style="padding-bottom:4px">
            <input type="range" id="rng-gpu-br" min="1" max="10" value="${cur.brightness}" />
          </div>
        </div>

        <div class="field-block span-2">
          <span class="field-label">${isTemp ? "Dải màu theo nhiệt độ (Mát → Ấm → Nóng)" : (isMulti ? "3 màu chuyển tiếp" : "Màu sắc")}</span>
          <div class="swatch-row">
            <input class="color-input" id="col-gpu-0" type="color" value="${esc(cur.colors[0] || "#ff4000")}" />
            ${isMulti ? `
              <input class="color-input" id="col-gpu-1" type="color" value="${esc(cur.colors[1] || "#00a0ff")}" />
              <input class="color-input" id="col-gpu-2" type="color" value="${esc(cur.colors[2] || "#ff0030")}" />
            ` : SWATCHES.map((sw) => `<button type="button" class="swatch-btn" data-sw="${sw}" style="background:${sw}"></button>`).join("")}
          </div>
        </div>

        ${isTemp ? `
          <div class="field-block span-2">
            <span class="field-label">Cảm biến &amp; ngưỡng nhiệt độ</span>
            <div class="inline-actions">
              <select class="glass-select" id="sel-gpu-tsrc" style="flex:1">
                <option value="gpu">GPU (nhiệt độ nhân)</option>
                <option value="[Tổng hợp] CPU Package (Tctl/Tdie)">CPU Package</option>
                <option value="[Tổng hợp] RAM nóng nhất (SPD Hub)">RAM nóng nhất</option>
              </select>
              <span class="muted-label">Từ</span>
              <input class="glass-input" id="inp-gpu-tlo" type="number" style="width:60px" value="${gc.temp_led.t_low}" />
              <span class="muted-label">đến</span>
              <input class="glass-input" id="inp-gpu-thi" type="number" style="width:60px" value="${gc.temp_led.t_high}" />
              <span class="muted-label">°C</span>
            </div>
          </div>
        ` : ""}
      </div>
    `;

    const ms = ed.querySelector("#sel-gpu-led-mode");
    (state.meta.vga_rgb_modes || []).forEach((m) => {
      const o = document.createElement("option");
      o.value = m;
      o.textContent = m;
      if (m === cur.mode) o.selected = true;
      ms.appendChild(o);
    });
    ms.addEventListener("change", () => {
      cur.mode = ms.value;
      persistGpuLed();
      renderGpuLedPanel();
    });

    const flashBtn = ed.querySelector("#btn-gpu-flash-zone");
    if (flashBtn) {
      flashBtn.addEventListener("click", async () => {
        toast(`Đang nháy thử ${zoneTitle}...`);
        await api().vga_led_identify(state.gpuLedZone);
      });
    }

    ed.querySelector("#rng-gpu-spd").addEventListener("input", (e) => {
      cur.speed = Number(e.target.value);
      e.target.closest(".field-block").querySelector(".field-label").textContent = `Tốc độ (${cur.speed}/6)`;
    });
    ed.querySelector("#rng-gpu-spd").addEventListener("change", persistGpuLed);

    ed.querySelector("#rng-gpu-br").addEventListener("input", (e) => {
      cur.brightness = Number(e.target.value);
      e.target.closest(".field-block").querySelector(".field-label").textContent = `Độ sáng (${cur.brightness}/10)`;
    });
    ed.querySelector("#rng-gpu-br").addEventListener("change", persistGpuLed);

    [0, 1, 2].forEach((i) => {
      const ci = ed.querySelector(`#col-gpu-${i}`);
      if (ci) {
        ci.addEventListener("input", () => {
          cur.colors[i] = ci.value;
          persistGpuLed();
        });
      }
    });
    ed.querySelectorAll(".swatch-btn").forEach((b) => {
      b.addEventListener("click", () => {
        cur.colors[0] = b.dataset.sw;
        ed.querySelector("#col-gpu-0").value = b.dataset.sw;
        persistGpuLed();
        renderGpuLedPanel();
      });
    });

    if (isTemp) {
      const ts = ed.querySelector("#sel-gpu-tsrc");
      ts.value = gc.temp_led.source || "gpu";
      ts.addEventListener("change", () => {
        gc.temp_led.source = ts.value;
        persistGpuLed();
      });
      ed.querySelector("#inp-gpu-tlo").addEventListener("change", (e) => {
        gc.temp_led.t_low = Number(e.target.value) || 35;
        persistGpuLed();
      });
      ed.querySelector("#inp-gpu-thi").addEventListener("change", (e) => {
        gc.temp_led.t_high = Number(e.target.value) || 65;
        persistGpuLed();
      });
    }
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
      else navigate("mb", state.mbSub);
    });
    $("home-mb-trigger").addEventListener("click", () => navigate("mb", "lcd"));
    $("home-gpu-trigger").addEventListener("click", () => navigate("gpu", "lcd"));
    document.querySelectorAll(".chan-row[data-nav]").forEach((row) => {
      row.addEventListener("click", () => {
        const [v, s] = row.dataset.nav.split(":");
        navigate(v, s);
      });
    });

    // Settings popover
    const pop = $("settings-popover");
    const gear = $("btn-settings");
    gear.addEventListener("click", (e) => {
      e.stopPropagation();
      const open = pop.classList.toggle("hidden");
      gear.classList.toggle("active", !open);
    });
    document.addEventListener("click", (e) => {
      if (!pop.classList.contains("hidden") && !pop.contains(e.target) && !gear.contains(e.target)) {
        pop.classList.add("hidden");
        gear.classList.remove("active");
      }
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
      if (res && res.ok) toast("Đã áp dụng đèn ARGB Mainboard.");
      else toast(res?.error || "Không áp dụng được đèn ARGB.", true);
    });
    $("btn-mb-led-off").addEventListener("click", async () => {
      const res = await api().mb_led_all_off();
      if (res && res.ok) {
        state.cfg.mb_led = res.mb_led;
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
      if (res && res.ok) toast("Đã áp dụng cấu hình quạt & bơm.");
    });

    // GPU Angle Switcher
    document.querySelectorAll("#gpu-angle-seg button").forEach((b) => {
      b.addEventListener("click", () => {
        state.gpuAngle = b.dataset.angle;
        renderGpuAngleButtons();
        refreshGpuHero(true);
      });
    });

    // GPU LCD Actions
    // Nguồn màn + đẩy thông số: chỉ là nháp, gửi xuống card khi bấm Áp dụng
    state.gpuDraft = {};
    $("sw-gpu-lcd-power").addEventListener("click", () => {
      const next = $("sw-gpu-lcd-power").getAttribute("aria-checked") !== "true";
      state.gpuDraft.power = next;
      setSwitch($("sw-gpu-lcd-power"), next);
      $("gpu-power-txt").textContent = next ? "BẬT" : "TẮT";
      dockSetDirty("gpu-sub-lcd", true);
    });
    $("sw-gpu-feed").addEventListener("click", () => {
      const next = $("sw-gpu-feed").getAttribute("aria-checked") !== "true";
      state.gpuDraft.feed = next;
      setSwitch($("sw-gpu-feed"), next);
      dockSetDirty("gpu-sub-lcd", true);
    });
    $("btn-gpu-lcd-apply").addEventListener("click", async () => {
      const gc = state.cfg.gpu;
      const m = Number(gc.lcd_mode || 0);
      const dr = state.gpuDraft || {};
      let res = { ok: true };
      if (dr.power !== undefined) res = await api().vga_lcd_power(dr.power);
      if (res && res.ok && dr.power !== false) {
        if (m <= 2) {
          res = await api().vga_lcd_set_mode(m);
          if (res && res.ok) res = await api().vga_lcd_apply_dash(gc.dash_mask, gc.dash_interval || 3);
        } else if (m === 7) {
          res = await api().vga_lcd_apply_carousel(gc.carousel, gc.carousel_interval || 5);
        } else {
          res = await api().vga_lcd_set_mode(m);
        }
      }
      if (res && res.ok && dr.feed !== undefined) res = await api().vga_lcd_set_feed(dr.feed);
      state.gpuDraft = {};
      refreshGpuHero(true);
      if (res && res.ok) toast("Đã áp dụng cài đặt màn Edge View.");
      else {
        dockSetDirty("gpu-sub-lcd", true);
        toast(res?.error || "Lỗi áp dụng màn Edge View.", true);
      }
    });
    $("btn-gpu-save").addEventListener("click", async () => {
      const res = await api().vga_lcd_save_flash();
      if (res && res.ok) toast("Đã lưu vào bộ nhớ màn hình card.");
      else toast(res?.error || "Lưu thất bại.", true);
    });
    $("btn-gpu-recover").addEventListener("click", async () => {
      const res = await api().vga_lcd_recover();
      if (res && res.ok) toast("Đang khôi phục màn Edge View...");
    });

    // GPU LED Actions
    document.querySelectorAll("#gpu-led-sync-seg button").forEach((b) => {
      b.addEventListener("click", () => {
        state.cfg.gpu.rgb_sync = b.dataset.sync === "1";
        api().vga_led_save({ rgb_sync: state.cfg.gpu.rgb_sync }); dockSetDirty("gpu-sub-led", true);
        renderGpuQuickZones();
        renderGpuLedPanel();
        refreshGpuHero(true);
      });
    });
    $("btn-gpu-led-apply").addEventListener("click", async () => {
      const res = await api().vga_led_apply();
      if (res && res.ok) toast("Đã áp dụng & lưu đèn LED card đồ họa.");
      else toast(res?.error || "Lỗi áp dụng LED card.", true);
    });
    $("btn-gpu-led-off").addEventListener("click", async () => {
      const res = await api().vga_led_all_off();
      if (res && res.ok) {
        state.cfg.gpu = res.gpu;
        renderGpuQuickZones();
        renderGpuLedPanel();
        dockSetDirty("gpu-sub-led", true);
      } else {
        toast(res?.error || "Lỗi tắt LED card.", true);
      }
    });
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
  window.__glacisSetHidden = function (isHidden) {
    state.hidden = !!isHidden;
    state.ssdWatching = isHidden ? false : null;   // backend tự ngừng khi ẩn; hiện lại thì báo lại
    if (!state.hidden && state.ready) ssdWatch(state.view === "mb" && state.mbSub === "ssd");
    if (!state.hidden && state.ready) {
      try { api().ui_state(state.view, state.view === "mb" ? state.mbSub : state.view === "gpu" ? state.gpuSub : ""); } catch (_) {}
    }
    if (!state.hidden && state.ready) {
      api().poll().then(applyTelemetry).catch(() => {});
      refreshMbLcdPreview(true);
      refreshGpuHero(true);
    }
  };

  let initBusy = false, staticBound = false, initFails = 0;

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
      state.mbDraft = Object.assign({}, data.mb_draft);

      // Build rig summary line from rig.json
      const items = (data.rig && data.rig.items) || [];
      const findItem = (k) => (items.find((x) => x[0] === k) || [])[1] || "";
      const cpuShort = findItem("CPU").replace(/^AMD\s+/i, "").toUpperCase() || "RYZEN 9 9950X3D";
      const memMatch = findItem("MEMORY").match(/\d+\s*GB/i);
      const memShort = memMatch ? `${memMatch[0].toUpperCase()} DDR5` : "48 GB DDR5";
      const dispShort = findItem("DISPLAY").replace(/5120\s*x\s*2160/i, "5K2K") || '40" 5K2K';
      $("home-rig-line").textContent = `${cpuShort} · ${memShort} · ${dispShort}`;

      applyTheme(state.cfg.ui_theme || "system", data.sys_theme);
      applyUiScale(state.cfg.ui_scale || 100);
      setSwitch($("sw-autostart"), !!data.autostart);
      setSwitch($("sw-close-tray"), state.cfg.close_to_tray !== false);

      state.ready = true;
      applyTelemetry(data.telemetry);
      navigate("home");
      startPolling();
    } catch (e) {
      // v2.3.4: không bỏ cuộc sau 1 lần lỗi — thử lại (trước đây lỗi 1 lần là giao diện đứng luôn)
      initFails += 1;
      console.error("GLACIS init error:", e);
      if (initFails === 6) toast("Không khởi tạo được giao diện GLACIS, đang thử lại…", true);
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
