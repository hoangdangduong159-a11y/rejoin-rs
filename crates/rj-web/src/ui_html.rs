// path: crates/rj-web/src/ui_html.rs
// context: Rust 2021 / rj-web / responsive Dark Glass Web Control Panel UI / Rejoin RS v5.0

pub const WEB_UI_HTML: &str = r#"<!DOCTYPE html>
<html lang="vi">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Rejoin RS v5.0 — Control Panel</title>
<style>
:root{
  --bg:#060913;--surface:rgba(13,20,36,0.9);--surface2:rgba(9,14,27,0.95);
  --line:rgba(148,163,184,0.18);--cyan:#22d3ee;--emerald:#10b981;--amber:#f59e0b;
  --rose:#f43f5e;--indigo:#6366f1;--text:#e2e8f0;--muted:#94a3b8;
}
*{box-sizing:border-box}
body{
  margin:0;padding:14px;min-height:100vh;color:var(--text);
  font-family:system-ui,-apple-system,Segoe UI,Roboto,sans-serif;
  background:radial-gradient(880px 380px at 10% -10%,rgba(34,211,238,0.14),transparent 60%),
             radial-gradient(760px 360px at 90% 0%,rgba(99,102,241,0.13),transparent 55%),var(--bg);
}
.mono{font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-variant-numeric:tabular-nums}
.wrap{max-width:1220px;margin:0 auto;display:grid;gap:12px}
.card{background:var(--surface);border:1px solid var(--line);border-radius:14px;padding:14px 16px}
.topbar{display:flex;flex-wrap:wrap;justify-content:space-between;align-items:center;gap:12px;border-color:rgba(34,211,238,0.28)}
.brand{display:flex;align-items:center;gap:12px}
.logo{width:40px;height:40px;border-radius:11px;display:grid;place-items:center;font-weight:800;color:var(--cyan);background:rgba(34,211,238,0.15);border:1px solid rgba(34,211,238,0.38)}
.title{font-weight:700;font-size:17px;display:flex;align-items:center;gap:8px;flex-wrap:wrap}
.sub{font-size:12px;color:var(--muted);margin-top:2px}
.pill{display:inline-flex;align-items:center;gap:6px;padding:3px 9px;border-radius:999px;font-size:11px;font-weight:700;border:1px solid var(--line);color:var(--muted)}
.pill.on{border-color:rgba(16,185,129,0.45);background:rgba(16,185,129,0.14);color:#34d399}
.dot{width:7px;height:7px;border-radius:50%;background:currentColor}
.bar{display:flex;flex-wrap:wrap;gap:7px;align-items:center}
button{border:1px solid var(--line);background:#111b30;color:var(--text);padding:7px 11px;border-radius:9px;cursor:pointer;font-size:12px;font-weight:600}
button:hover{border-color:var(--cyan);color:#fff}
button.pri{background:linear-gradient(135deg,#0891b2,#0284c7);border-color:rgba(34,211,238,0.55);color:#fff}
button.ok{background:rgba(16,185,129,0.18);border-color:rgba(16,185,129,0.45);color:#34d399}
button.warn{background:rgba(245,158,11,0.18);border-color:rgba(245,158,11,0.45);color:#fbbf24}
button.err{background:rgba(244,63,94,0.18);border-color:rgba(244,63,94,0.45);color:#fb7185}
button.chip.active{background:rgba(34,211,238,0.16);border-color:var(--cyan);color:#67e8f9}
.metrics{display:grid;grid-template-columns:repeat(auto-fit,minmax(175px,1fr));gap:10px}
.kpi-l{font-size:11px;color:var(--muted);text-transform:uppercase;font-weight:600}
.kpi-v{font-size:21px;font-weight:700;margin-top:4px}
.meter{height:5px;background:rgba(148,163,184,0.16);border-radius:999px;margin-top:8px;overflow:hidden}
.meter>span{display:block;height:100%;background:linear-gradient(90deg,var(--cyan),var(--indigo))}
.grid2{display:grid;grid-template-columns:repeat(auto-fit,minmax(320px,1fr));gap:12px}
table{width:100%;border-collapse:collapse;font-size:12.5px}
th,td{padding:9px 8px;border-bottom:1px solid var(--line);text-align:left}
th{color:var(--muted);font-size:11px;text-transform:uppercase}
.badge{padding:3px 8px;border-radius:999px;font-size:11px;font-weight:700;display:inline-block}
.RUNNING{background:rgba(16,185,129,0.16);color:#34d399}
.LAUNCHING,.WAITING_COOKIE,.PAUSED_CHALLENGE{background:rgba(245,158,11,0.16);color:#fbbf24}
.REJOINING,.ERROR,.RETIRED{background:rgba(244,63,94,0.16);color:#fb7185}
.IDLE,.STOPPED,.ROTATING{background:rgba(34,211,238,0.14);color:#67e8f9}
textarea,input,select{width:100%;background:var(--surface2);color:var(--text);border:1px solid var(--line);border-radius:9px;padding:8px 10px;font-size:12px}
.row{display:flex;gap:8px;align-items:center}.row>*{flex:1}
.checks{display:grid;grid-template-columns:repeat(auto-fit,minmax(145px,1fr));gap:6px;margin:10px 0;font-size:12px}
label.chk{display:flex;align-items:center;gap:7px;background:var(--surface2);padding:7px 9px;border-radius:9px;border:1px solid var(--line)}
label.chk input{width:auto}
.logs{max-height:240px;overflow:auto;background:#04070f;padding:10px 12px;border-radius:10px;border:1px solid var(--line);font-size:11.5px;line-height:1.5}
.screen-box{display:none}.screen-box.open{display:block}
.screen-img{max-width:100%;max-height:440px;border-radius:10px;border:1px solid var(--line);display:block;margin:8px auto 0}
#toast{position:fixed;bottom:16px;right:16px;background:#091122;border:1px solid var(--cyan);color:#fff;padding:9px 14px;border-radius:10px;font-size:12px;font-weight:600;display:none}
</style>
</head>
<body>
<div class="wrap">
  <div class="card topbar">
    <div class="brand">
      <div class="logo">RS</div>
      <div>
        <div class="title">
          <span>Rejoin RS v5.0 — Control Panel</span>
          <span class="pill" id="live_pill"><span class="dot"></span><span id="live_txt">Connecting</span></span>
        </div>
        <div class="sub" id="sub">Loading runtime telemetry...</div>
      </div>
    </div>
    <div class="bar">
      <button class="pri" onclick="sortNow()">Xếp Tab</button>
      <button onclick="toggleScreen()">Màn Hình</button>
      <button onclick="act('clean_ram')">Dọn RAM</button>
      <button onclick="act('optimize_cloud')">Tối Ưu Cloud</button>
      <button onclick="act('sync_download')">Sync Download</button>
      <button onclick="act('webhook_test')">Test Discord</button>
      <button onclick="setToken()">Token</button>
    </div>
  </div>

  <div class="card topbar">
    <div class="bar">
      <strong>Bố cục cửa sổ:</strong>
      <button class="chip" id="mode_left_to_right" onclick="setLayoutMode('left_to_right')">Trái → Phải</button>
      <button class="chip" id="mode_horizontal_strip" onclick="setLayoutMode('horizontal_strip')">Dải ngang</button>
      <button class="chip" id="mode_grid" onclick="setLayoutMode('grid')">Lưới đều</button>
      <button class="chip" id="mode_tiny" onclick="setLayoutMode('tiny')">Thu nhỏ</button>
    </div>
    <button id="btn_autosort" onclick="toggleAutoSort()">Auto-Sort: ON</button>
  </div>

  <div class="metrics">
    <div class="card"><div class="kpi-l">CPU</div><div class="kpi-v mono" id="k_cpu">-</div><div class="meter"><span id="m_cpu" style="width:0%"></span></div></div>
    <div class="card"><div class="kpi-l">RAM</div><div class="kpi-v mono" id="k_ram">-</div><div class="meter"><span id="m_ram" style="width:0%"></span></div></div>
    <div class="card"><div class="kpi-l">Disk Free</div><div class="kpi-v mono" id="k_disk">-</div></div>
    <div class="card"><div class="kpi-l">Cookie Queue</div><div class="kpi-v mono" id="k_queue">-</div><div class="sub" id="k_qsub">-</div></div>
  </div>

  <div class="card screen-box" id="screen_box">
    <div class="topbar"><strong>Live Screenshot</strong><button onclick="refreshScreen()">Chụp lại</button></div>
    <img id="screen_img" class="screen-img" alt="device screenshot">
  </div>

  <div class="card">
    <div class="topbar" style="margin-bottom:8px">
      <strong>Danh sách Clone / Instances</strong>
      <div class="bar">
        <button class="ok" onclick="act('rejoin_instance','all')">Rejoin Tất Cả</button>
        <button onclick="act('reload_config')">Reload Config</button>
      </div>
    </div>
    <table>
      <thead><tr><th>Tên</th><th>Package</th><th>Account</th><th>Trạng thái</th><th>RAM / FPS</th><th>Rejoin / Rotate</th><th>Thao tác</th></tr></thead>
      <tbody id="inst_tbody"></tbody>
    </table>
  </div>

  <div class="grid2">
    <div class="card">
      <strong>Nạp Cookie & Đổi Link Hàng Loạt</strong>
      <div style="margin-top:8px">
        <textarea id="cookie_box" rows="4" placeholder="Dán cookie (mỗi dòng 1 account)..."></textarea>
        <div class="bar" style="margin-top:8px">
          <button class="pri" onclick="addCookies(false)">Thêm Cookie</button>
          <button onclick="addCookies(true)">Thêm & Lọc Trùng</button>
        </div>
      </div>
      <div class="row" style="margin-top:12px">
        <input id="link_inst" value="all" placeholder="all hoặc tên instance">
        <input id="link_target" placeholder="PlaceID hoặc VIP link">
        <button class="ok" style="flex:0 0 auto" onclick="applyLink()">Áp Link</button>
      </div>
    </div>

    <div class="card">
      <strong>Tiêu chí đổi acc Blox Fruits (config-change.json)</strong>
      <div class="row" style="margin-top:8px">
        <input id="bf_level" type="number" placeholder="Level">
        <input id="bf_beli" type="number" placeholder="Beli">
        <input id="bf_frag" type="number" placeholder="Fragment">
        <input id="bf_race" placeholder="Race (vd: 4 hoặc Cyborg V4)">
      </div>
      <div class="checks" id="bf_checks"></div>
      <button class="pri" onclick="saveBf()">Lưu config-change.json</button>
    </div>
  </div>

  <div class="card">
    <strong>Runtime Logs</strong>
    <div class="logs mono" id="logs_box"></div>
  </div>
</div>
<div id="toast"></div>
<script>
const BF_KEYS=['pull_level','god_human','sanguine_art','cursed_dual_katana','true_triple_katana','shark_anchor','skull_guitar','mirror_fractal','valkyrie_helm'];
let cfgSummary={sort_tabs:true,sort_tabs_mode:'left_to_right'};
let bfInit=false;
function tok(){return localStorage.getItem('rj_token')||'';}
function hdrs(){const h={'Content-Type':'application/json'};if(tok())h['Authorization']='Bearer '+tok();return h;}
function toast(m){const t=document.getElementById('toast');t.textContent=m;t.style.display='block';clearTimeout(t._tm);t._tm=setTimeout(()=>t.style.display='none',2600);}
function setToken(){const v=prompt('Nhập Bearer Token (để trống nếu không đặt):',tok());if(v!==null){localStorage.setItem('rj_token',v.trim());refresh();}}
function esc(s){return String(s??'').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));}
async function act(action,instance='',extra={}){
  const r=await fetch('/api/action',{method:'POST',headers:hdrs(),body:JSON.stringify({action,instance,...extra})});
  const d=await r.json().catch(()=>({ok:false}));
  toast(d.ok?('OK: '+action):('Lỗi: '+(d.error||r.status)));
  refresh();
}
function sortNow(){act('sort_tabs','',{mode:cfgSummary.sort_tabs_mode});}
function setLayoutMode(mode){act('set_tab_layout','',{sort_tabs:cfgSummary.sort_tabs,mode});}
function toggleAutoSort(){act('set_tab_layout','',{sort_tabs:!cfgSummary.sort_tabs,mode:cfgSummary.sort_tabs_mode});}
function toggleScreen(){const b=document.getElementById('screen_box');b.classList.toggle('open');if(b.classList.contains('open'))refreshScreen();}
function refreshScreen(){const q=tok()?('&token='+encodeURIComponent(tok())):'';document.getElementById('screen_img').src='/api/screenshot.png?t='+Date.now()+q;}
async function addCookies(prune){
  const text=document.getElementById('cookie_box').value;
  const r=await fetch('/api/cookies',{method:'POST',headers:hdrs(),body:JSON.stringify({text,prune})});
  const d=await r.json().catch(()=>({}));
  if(d.ok){document.getElementById('cookie_box').value='';toast('Đã thêm '+d.added+' cookie');refresh();}else toast('Lỗi nạp cookie');
}
async function applyLink(){
  const instance=document.getElementById('link_inst').value.trim()||'all';
  const target=document.getElementById('link_target').value.trim();
  const r=await fetch('/api/links',{method:'POST',headers:hdrs(),body:JSON.stringify({instance,target})});
  const d=await r.json().catch(()=>({}));
  toast(d.ok?('Đã cập nhật '+d.updated+' instance'):'Lỗi cập nhật link');
  refresh();
}
async function saveBf(){
  const body={
    level:Number(document.getElementById('bf_level').value||0),
    beli:Number(document.getElementById('bf_beli').value||0),
    fragment:Number(document.getElementById('bf_frag').value||0),
    race_ver:document.getElementById('bf_race').value.trim()||0
  };
  for(const k of BF_KEYS){const el=document.getElementById('chk_'+k);if(el)body[k]=el.checked;}
  const r=await fetch('/api/change-config',{method:'POST',headers:hdrs(),body:JSON.stringify(body)});
  const d=await r.json().catch(()=>({}));
  toast(d.ok?'Đã lưu config-change.json':'Lỗi lưu cấu hình');
}
async function refresh(){
  try{
    const r=await fetch('/api/status',{headers:hdrs()});
    if(r.status===401){document.getElementById('live_txt').textContent='Unauthorized';return;}
    const d=await r.json();
    const pill=document.getElementById('live_pill');
    pill.classList.toggle('on',!!d.daemon_alive);
    document.getElementById('live_txt').textContent=d.daemon_alive?'Daemon Live':'Standalone';
    if(d.config_summary)cfgSummary=d.config_summary;
    document.getElementById('btn_autosort').textContent='Auto-Sort: '+(cfgSummary.sort_tabs?'ON':'OFF');
    for(const m of ['left_to_right','horizontal_strip','grid','tiny']){
      const el=document.getElementById('mode_'+m);
      if(el)el.classList.toggle('active',cfgSummary.sort_tabs_mode===m);
    }
    const sys=d.system||{};
    document.getElementById('k_cpu').textContent=(sys.cpu_percent??0).toFixed(1)+'%';
    document.getElementById('m_cpu').style.width=Math.min(100,sys.cpu_percent||0)+'%';
    document.getElementById('k_ram').textContent=(sys.mem_used_mb||0)+' / '+(sys.mem_total_mb||0)+' MB';
    const ramPct=sys.mem_total_mb?Math.min(100,(sys.mem_used_mb/sys.mem_total_mb)*100):0;
    document.getElementById('m_ram').style.width=ramPct+'%';
    document.getElementById('k_disk').textContent=(sys.disk_free_gb??0).toFixed(2)+' GB';
    const c=d.counts||{};
    document.getElementById('k_queue').textContent=c.queued??0;
    document.getElementById('k_qsub').textContent='Done: '+(c.done||0)+' | Dead: '+(c.dead||0)+' | Active: '+(c.assigned||0);
    document.getElementById('sub').textContent='Device: '+(cfgSummary.device_name||'default')+' | Uptime: '+(sys.uptime_seconds||0)+'s';
    const tb=document.getElementById('inst_tbody');
    tb.innerHTML=(d.instances||[]).map(i=>`<tr>
      <td><strong>${esc(i.name)}</strong></td>
      <td class="mono">${esc(i.package)}</td>
      <td>${esc(i.username||'-')}</td>
      <td><span class="badge ${esc(i.status)}">${esc(i.status)}</span></td>
      <td class="mono">${i.ram_mb!=null?i.ram_mb+'MB':'-'} / ${i.fps!=null?i.fps+'fps':'-'}</td>
      <td class="mono">${i.rejoin_count||0} / ${i.rotate_count||0}</td>
      <td><div class="bar">
        <button class="ok" onclick="act('rejoin_instance','${esc(i.name)}')">Rejoin</button>
        <button class="warn" onclick="act('rotate_instance','${esc(i.name)}')">Rotate</button>
        <button class="err" onclick="act('stop_instance','${esc(i.name)}')">Stop</button>
      </div></td>
    </tr>`).join('')||'<tr><td colspan="7">Chưa có instance nào</td></tr>';
    if(!bfInit&&d.change_config){
      bfInit=true;const cc=d.change_config;
      document.getElementById('bf_level').value=cc.level||0;
      document.getElementById('bf_beli').value=cc.beli||0;
      document.getElementById('bf_frag').value=cc.fragment||0;
      document.getElementById('bf_race').value=cc.race_ver??'';
      document.getElementById('bf_checks').innerHTML=BF_KEYS.map(k=>`<label class="chk"><input type="checkbox" id="chk_${k}" ${cc[k]?'checked':''}>${k}</label>`).join('');
    }
    document.getElementById('logs_box').innerHTML=(d.logs||[]).map(l=>`<div>${esc(l)}</div>`).join('');
  }catch(_){}
}
refresh();setInterval(refresh,3000);
</script>
</body>
</html>
"#;
