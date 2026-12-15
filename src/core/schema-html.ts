import {
  externalEndpoints,
  type SchemaDiagramModel,
  type DiagramField,
  type DiagramEndpoint,
} from "./schema-diagram.js";

function escape(value: string): string {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

// Only UI strings belong here. Schema names, paths and type identifiers are user data.
const messages = {
  schema: { en: "API schema", ja: "APIスキーマ" },
  title: { en: "API references", ja: "APIの参照関係" },
  language: { en: "Language", ja: "表示言語" },
  search: { en: "Search APIs or paths", ja: "API名・参照パスで検索" },
  endpoints: { en: "Endpoints", ja: "エンドポイント" },
  all: { en: "All APIs", ja: "すべてのAPI" },
  map: { en: "Map", ja: "マップ" },
  list: { en: "List", ja: "一覧" },
  fields: { en: "Fields", ja: "フィールド定義" },
  unique: { en: "Unique", ja: "重複禁止" },
  outside: { en: "Outside scope", ja: "取得対象外" },
  single: { en: "Single", ja: "単一" },
  multiple: { en: "Multiple", ja: "複数" },
  required: { en: "Required", ja: "必須" },
  optional: { en: "Optional", ja: "任意" },
  self: { en: "Self", ja: "自己参照" },
  filtered: { en: "Filtered export", ja: "絞り込み済み" },
  incoming: { en: "Incoming", ja: "参照元" },
  outgoing: { en: "Outgoing", ja: "参照先" },
  both: { en: "Both directions", ja: "参照元・参照先" },
  isolated: { en: "No matching references", ja: "該当する参照がないAPI" },
  empty: {
    en: "No matches. Try another API or field.",
    ja: "一致する参照がありません。別のAPI名や参照パスで検索してください。",
  },
  note: {
    en: "Only references defined in the included schemas are shown. Content usage is not checked.",
    ja: "読み込んだスキーマに定義された参照を表示しています。個々のコンテンツの使用状況は含みません。",
  },
} as const;

function label(key: keyof typeof messages) {
  return `<span data-label="${key}">${escape(messages[key].en)}</span>`;
}

function fields(items: DiagramField[]): string {
  return items
    .map(
      (f) => `<div class="field">
    <div><code>${escape(f.fieldId)}</code> ${f.name === f.fieldId ? "" : escape(f.name)}</div>
    <small>${escape(f.kind)} ${f.referencedApiEndpoint ? "→ " + escape(f.referencedApiEndpoint) : escape(f.customFieldId ?? "")} ${f.required ? " · " + label("required") : ""}${f.isUnique ? " · " + label("unique") : ""}</small>
    ${f.selectValues.length ? "<small>" + escape(f.selectValues.join(" / ")) + "</small>" : ""}
  </div>`,
    )
    .join("");
}

function definition(api: DiagramEndpoint) {
  return `<details class="definition" data-id="${escape(api.endpoint)}" hidden>
    <summary>${label("fields")} · ${escape(api.endpoint)} (${api.fields.length})</summary>
    ${fields(api.fields)}
    ${api.customFields.map((def) => `<details><summary>${escape(def.name)} · ${escape(def.fieldId)}</summary>${fields(def.fields)}</details>`).join("")}
  </details>`;
}

export function renderSchemaDiagramHtml(
  model: SchemaDiagramModel,
  options: { serviceDomain?: string | null; focus?: string; direction?: string } = {},
): string {
  const title = options.serviceDomain ? escape(options.serviceDomain) : label("schema");
  const direction =
    options.direction === "incoming" || options.direction === "outgoing"
      ? options.direction
      : "both";
  const apis = new Map(model.endpoints.map((api) => [api.endpoint, api]));
  const outside = externalEndpoints(model);
  const ids = [...apis.keys(), ...outside];
  const connected = new Set(model.relations.flatMap((r) => [r.from, r.to]));
  const groups = new Map<string, typeof model.relations>();
  for (const r of model.relations) {
    const group = groups.get(r.from) ?? [];
    group.push(r);
    groups.set(r.from, group);
  }
  function node(id: string) {
    const api = apis.get(id);
    const name = api?.name ?? id;
    return `<button class="node${api ? "" : " external"}" data-id="${escape(id)}">
      <b>${escape(name)}</b>${api && name !== id ? `<code>${escape(id)}</code>` : ""}${api ? "" : "<small>" + label("outside") + "</small>"}
    </button>`;
  }
  const map = [...groups]
    .map(
      ([from, links]) => `
    <section class="group" data-source="${escape(from)}">
      <div class="source">${node(from)}</div>
      <div class="branches">${links
        .map(
          (r) => `
        <div class="branch" data-target="${escape(r.to)}">
          <div class="edge"><code>${escape(r.fieldPath)}</code>
          <small>${label(r.multiple ? "multiple" : "single")} · ${label(r.required ? "required" : "optional")}${from === r.to ? " · " + label("self") : ""}</small></div>
          ${node(r.to)}
        </div>`,
        )
        .join("")}</div>
    </section>`,
    )
    .join("");
  const isolated = ids.filter((id) => !connected.has(id));
  return `<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>${escape(options.serviceDomain || messages.schema.en)} · ${messages.title.en}</title>
<style>${styles}</style></head>
<body data-focus="${escape(options.focus ?? "")}">
<header><strong>mcms-cli</strong><span class="slash">/</span><span id="service">${title}</span>
<div id="language" role="group" aria-label="Language">
<button lang="ja" type="button">日本語</button><button lang="en" type="button">EN</button>
</div></header>
<main>
<aside>
<input type="search" placeholder="${messages.search.en}" aria-label="${messages.search.en}">
<nav aria-label="Endpoints">
<button data-id="">${label("all")}</button>
${ids.map((id) => `<button data-id="${escape(id)}" class="${apis.has(id) ? "" : "external"}">${escape(id)}${apis.has(id) ? "" : " · " + label("outside")}</button>`).join("")}
</nav>
</aside>
<article>
<div class="toolbar"><div><h1 tabindex="-1">API references</h1>
<div id="stats" aria-live="polite"></div></div>
<div class="toggle"><button aria-pressed="true" id="map">${label("map")}</button><button aria-pressed="false" id="list">${label("list")}</button></div></div>
${options.focus ? `<p>${label("filtered")} · ${escape(options.focus)} · ${label(direction)}</p>` : ""}
${model.endpoints.map(definition).join("")}
<div id="views">
${map}
<section id="isolated"><h2>${label("isolated")}</h2><div>${isolated.map(node).join("")}</div></section>
</div>
<p id="empty" hidden>${label("empty")}</p>
<footer>${label("note")}</footer>
</article></main>
<script>${behavior}</script>
</body></html>\n`;
}

// All schema values are escaped into markup. No user data is evaluated as script.
const behavior = `
const find = selector => document.querySelector(selector);
const all = selector => [...document.querySelectorAll(selector)];
const search = find('input');
let focusId = document.body.dataset.focus;
const messages = ${JSON.stringify(messages).replaceAll("<", "\\u003c")};
const text = key => messages[key][document.documentElement.lang];
function setLanguage(lang) {
  document.documentElement.lang = lang;
  for (const label of all('[data-label]')) label.textContent = text(label.dataset.label);
  for (const button of all('#language button')) button.setAttribute('aria-pressed',String(button.lang===lang));
  find('#language').setAttribute('aria-label',text('language'));
  find('nav').setAttribute('aria-label',text('endpoints'));
  search.placeholder = text('search');
  search.setAttribute('aria-label',text('search'));
  document.title = find('#service').textContent+' · '+text('title');
  update();
}
function update() {
  const query = search.value.toLowerCase().trim();
  const matches = element => {
    const name = element.querySelector('b')?.textContent ?? element.dataset.id ?? element.textContent;
    return [name,element.dataset.id].some(value=>value?.toLowerCase().includes(query));
  };
  let incoming=0, outgoing=0, self=0, count=0;
  const visible = new Set();
  const external = new Set(all("nav .external").map(button=>button.dataset.id));
  for (const section of all('.group')) {
    const from = section.dataset.source;
    const sourceMatches = matches(section.querySelector('.source button'));
    const shown = [];
    for (const row of section.querySelectorAll('.branch')) {
      const to = row.dataset.target;
      row.hidden = !!(focusId && focusId!==from && focusId!==to) ||
        !(sourceMatches || matches(row.querySelector('button')) || matches(row.querySelector('code')));
      row.classList.remove('first','last');
      if(row.hidden) continue;
      shown.push(row);
      visible.add(from);
      visible.add(to);
      count++;
      if(from===to) self++;
      else if(from===focusId) outgoing++;
      else incoming++;
    }
    section.hidden = !shown.length;
    shown.at(0)?.classList.add('first');
    shown.at(-1)?.classList.add('last');
  }
  let isolated=0;
  for(const button of all('#isolated button')){
    button.hidden=!!(focusId && focusId!==button.dataset.id) || !matches(button);
    if(!button.hidden) {isolated++;visible.add(button.dataset.id);}
  }
  find('#isolated').hidden=!isolated;
  find('#empty').hidden=!!visible.size;
  for(const button of all('[data-id]')) {
    const active=button.dataset.id===focusId;
    if(button.tagName==='DETAILS') button.hidden=!active;
    else button.setAttribute('aria-pressed',String(active));
    if(button.closest('nav')) button.hidden=!!(query && button.dataset.id && !active && !visible.has(button.dataset.id) && !matches(button));
  }
  find('h1').textContent=focusId||text('title');
  const missing = [...visible].filter(id=>external.has(id)).length;
  const included = visible.size-missing;
  const ja = document.documentElement.lang==='ja';
  const stats=[];
  if(focusId) {
    stats.push(ja?'参照元 '+incoming+'件':incoming+' incoming');
    if(external.has(focusId)) stats.push(text('outside'));
    else stats.push(ja?'参照先 '+outgoing+'件':outgoing+' outgoing',ja?'自己参照 '+self+'件':self+' self');
  } else {
    stats.push(ja?'API '+included+'件':included+(included===1?' API':' APIs'));
    if(missing) stats.push(ja?'取得対象外 '+missing+'件':missing+' outside scope');
    stats.push(ja?'参照 '+count+'件':count+(count===1?' reference':' references'));
  }
  find('#stats').textContent=stats.join(' · ');
}
for(const button of all('button[data-id]')) button.onclick=()=>{
  focusId=button.dataset.id;
  search.value='';
  update();
  find('h1').focus({preventScroll:true});
  window.scrollTo(0,0);
};
for(const button of all('.toggle button')) button.onclick=()=>{
  find('#views').classList.toggle('list',button.id==='list');
  for(const item of all('.toggle button')) item.setAttribute('aria-pressed',String(item===button));
};
search.oninput=update;
for(const button of all('#language button')) button.onclick=()=>setLanguage(button.lang);
const preferred=navigator.languages?.length?navigator.languages:[navigator.language];
setLanguage(preferred.map(tag=>tag.toLowerCase().split('-')[0]).find(lang=>lang==='ja'||lang==='en')||'en');
`;

const styles = `
*{box-sizing:border-box}
[hidden]{display:none!important}
:root{--ink:#152436;--muted:#54657a;--border:#dce3ed;--blue:#3546aa;--tint:#eff2ff;--line:#61a59b}
body{margin:0;background:#f7f9fc;color:var(--ink);font:14px/1.6 system-ui,sans-serif;overflow-wrap:anywhere}
header{display:flex;gap:16px;align-items:center;padding:12px 4vw;border-bottom:1px solid var(--border);background:white}
strong,code{font:600 14px/1.5 ui-monospace,monospace}
strong{color:var(--blue);font-size:16px}
.slash{color:#96a2b5}
#language{margin-left:auto;display:flex;flex:none;gap:2px;background:#f1f4f9;border-radius:8px;padding:3px}
#language button{font-size:13px;color:var(--muted);padding:4px 10px;border-radius:6px}
#language [aria-pressed=true]{background:white;color:var(--blue);font-weight:600;box-shadow:0 1px 3px #162f601f}
@media(max-width:640px){header{gap:9px;padding-block:11px;flex-wrap:wrap}#language button{padding:6px 9px}}
main{max-width:1440px;margin:auto;display:grid;grid-template-columns:220px minmax(0,1fr);gap:3vw;padding:36px 4vw}
aside{min-width:0;position:sticky;top:20px;align-self:start}
button,input{color:inherit;font:inherit;background:none;border:0;border-radius:8px;cursor:pointer;padding:8px 14px;overflow-wrap:anywhere}
button:hover,summary:hover{color:var(--blue);background:var(--tint)}
input{width:100%;background:white;border:1px solid var(--border);cursor:text}
nav{display:grid;gap:3px;margin-top:16px;max-height:calc(100vh - 110px);overflow:auto}
nav button{text-align:left}
nav button:first-child{font-weight:650}
nav button[aria-pressed=true]{background:#e4e9ff;color:var(--blue);font-weight:650}
.toolbar,.toggle{display:flex;align-items:center}
.toolbar{justify-content:space-between;gap:12px;flex-wrap:wrap;margin-bottom:24px}
.toggle{background:white;border:1px solid var(--border);padding:3px;border-radius:10px}
.toggle button{padding:6px 18px}
.toggle [aria-pressed=true]{background:var(--blue);color:white}
h1,h2{margin:0;line-height:1.35}
h1{font-size:26px;outline:none;letter-spacing:-.6px}
h2{font-size:15px;margin-bottom:14px}
small,footer,#stats,p{color:var(--muted);font-size:13px}
#stats{margin-top:5px}
footer{margin:22px 0}
.group,#isolated,.definition{border:1px solid var(--border);background:white;border-radius:14px;margin-bottom:16px;padding:24px}
.group{display:grid;grid-template-columns:32% minmax(0,1fr);align-items:center}
.node{display:grid;gap:2px;width:100%;text-align:left;padding:14px 16px;border:1px solid #cbd5ef;background:#f5f7ff;border-radius:10px;color:#243682}
.node b{font-size:15px}
.node code{font-size:12px;color:var(--muted);font-weight:500}
.source .node{background:var(--tint)}
.node:hover,.node[aria-pressed=true]{border-color:var(--blue);box-shadow:0 0 0 1px var(--blue)}
.external{color:var(--muted);background:#f7f8fb;border-style:dashed}
.branches{padding-left:10%;position:relative}
.branches:before,.branch:before,.edge:before,.edge:after{position:absolute;content:"";top:50%;border-top:1.5px solid var(--line)}
.branches:before{left:0;width:10%}
.branch{position:relative;display:grid;grid-template-columns:minmax(0,48%) minmax(0,1fr);align-items:center;padding:11px 0}
.branch:before{top:0;bottom:0;border-top:none;border-left:1.5px solid var(--line)}
.first:before{top:50%}.last:before{bottom:50%}
.edge{position:relative;display:grid;text-align:center;gap:9px;padding:0 10px;color:#06675c}
.edge:before{left:0;right:0}
.edge:after{right:0;transform:translateY(-43%);border:4px solid transparent;border-left:7px solid #338376;border-right:0}
.edge code{align-self:end}
.edge small{font-size:12px}
.edge{grid-template-rows:1fr 1fr}
#isolated>div{display:grid;gap:10px;grid-template-columns:repeat(auto-fit,minmax(min(210px,100%),1fr))}
.list .group{align-items:start;padding:14px 20px}
.list .branch{padding:0;gap:8px}
.list .branch+.branch{border-top:1px solid var(--border)}
.list .node,.list .source .node{border:none;background:none;padding:8px 0}
.list .node:hover{text-decoration:underline}
.list .node[aria-pressed=true]{box-shadow:none;color:var(--blue)}
.list .branches{padding:0}
.list .edge{gap:0;grid-template-rows:auto;text-align:left}
.list .branches:before,.list .branch:before,.list .edge:before,.list .edge:after{display:none}
.definition{padding:0 18px}
summary{padding:12px 0;font-weight:600;cursor:pointer;color:var(--blue)}
.field,details details{border-top:1px solid var(--border);padding:8px 0}
.field small{display:block}
@media(max-width:980px){
 main{grid-template-columns:minmax(0,1fr);padding:20px 4vw;gap:22px}
 aside{position:static}nav{display:flex;overflow:auto;margin-top:10px}nav button{flex:none;white-space:nowrap}
}
@media(max-width:640px){
 h1{font-size:21px}.toggle button{padding:4px 10px}.toolbar{margin-bottom:16px}
 .group,.list .group{display:block;padding:16px}
 .node{padding:10px 12px}.branches{padding-left:16px;margin-left:12px;border-left:1.5px solid var(--line)}
 .branches:before,.branch:before,.edge:before,.edge:after{display:none}
 .branch{grid-template-columns:minmax(0,1fr);gap:6px;padding:12px 0 0}
 .edge{display:block;text-align:left;padding:0}
 .edge:before{display:inline;content:"↳ ";position:static;border:none}
 .edge small{margin-left:8px}
 .list .branches{border:none;margin-left:0}.list .branch{grid-template-columns:1fr 1fr;gap:8px}
 .list .edge small{display:block;margin:0}
}
`;
