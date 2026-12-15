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
  isolated: { en: "No matching references", ja: "参照関係のないAPI" },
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
  const names = new Set<string>();
  const duplicates = new Set<string>();
  for (const id of ids) {
    const name = apis.get(id)?.name ?? id;
    if (names.has(name)) duplicates.add(name);
    names.add(name);
  }
  const navigation = ids
    .map((id) => {
      const api = apis.get(id);
      const name = api?.name ?? id;
      const suffix = duplicates.has(name) && name !== id ? " (" + id + ")" : "";
      return `<button data-id="${escape(id)}"${api ? "" : ' class="external"'}><span>${escape(name + suffix)}</span>${api ? "" : " · " + label("outside")}</button>`;
    })
    .join("");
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
<aside><div class="filters">
<input type="search" placeholder="${messages.search.en}" aria-label="${messages.search.en}">
<nav aria-label="Endpoints">
<button data-id="">${label("all")}</button>
${navigation}
</nav>
</div></aside>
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
    const name = element.firstElementChild?.textContent ?? element.textContent;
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
  let heading = text('title');
  for(const button of all('[data-id]')) {
    const active=button.dataset.id===focusId;
    if(button.tagName==='DETAILS') button.hidden=!active;
    else button.setAttribute('aria-pressed',String(active));
    if(button.closest('nav')) {
      if(active && focusId) heading=button.firstElementChild.textContent;
      button.hidden=!!(query && button.dataset.id && !active && !visible.has(button.dataset.id) && !matches(button));
    }
  }
  find('h1').textContent=heading;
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
  find('nav [aria-pressed=true]').scrollIntoView({block:'nearest',inline:'nearest'});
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
:root{
  --ink:#2b2c30; --muted:#59616a; --border:#e3e6e9; --surface:#f8f9fa;
  --line:#868e96; --accent:#2358b8; --active:#f1f6ff;
}
body{margin:0;background:white;color:var(--ink);font:14px/1.6 system-ui,"Hiragino Sans","Yu Gothic UI",sans-serif;line-break:strict;overflow-wrap:anywhere}
button,input{color:inherit;font:inherit;background:none;border:0;border-radius:4px;cursor:pointer;padding:8px 12px;overflow-wrap:anywhere}
button:hover,summary:hover{background:#e9ecef}
:is(button,input,summary):focus-visible{outline:2px solid var(--accent);outline-offset:-2px}
code{font:500 14px/1.5 ui-monospace,monospace}
small,footer,#stats,p{color:var(--muted);font-size:13px}
header,#language,.toolbar,.toggle{display:flex;align-items:center}
header{padding:10px 24px;gap:14px;border-bottom:1px solid var(--border)}
strong{font-size:16px;white-space:nowrap}
.slash{color:#adb5bd}
#language{margin-left:auto;flex:none;gap:4px}
#language button{font-size:13px;color:var(--muted);padding:6px 10px}
#language [aria-pressed=true]{background:#e9ecef;color:var(--ink);font-weight:600}

main{display:grid;grid-template-columns:246px minmax(0,1fr)}
aside{min-width:0;background:var(--surface);border-right:1px solid var(--border)}
.filters{position:sticky;top:0;padding:24px 16px;height:calc(100dvh - 54px);display:flex;flex-direction:column}
input{width:100%;background:white;border:1px solid #ced4da;cursor:text;padding:9px 12px}
nav{display:grid;gap:2px;margin-top:16px;overflow:auto}
nav button{text-align:left;font-weight:500}
nav button[aria-pressed=true]{background:#e1e5e8;font-weight:650}
article{width:100%;max-width:1280px;margin:0 auto;min-width:0;padding:32px clamp(22px,4vw,72px)}
.toolbar{justify-content:space-between;gap:12px;flex-wrap:wrap;padding-bottom:20px;border-bottom:1px solid var(--border)}
.toggle{gap:4px}
.toggle button{padding:7px 16px}
.toggle [aria-pressed=true]{background:var(--ink);color:white}
.toggle button:focus-visible{outline-offset:2px}
h1,h2{margin:0;line-height:1.35}
h1{font-size:22px;outline:none}
h2{font-size:14px;margin-bottom:14px;color:var(--muted);font-weight:500}
#stats{margin-top:5px}
footer{margin:22px 0;line-height:1.8}
.group,#isolated,.definition{border-bottom:1px solid var(--border);padding:24px 0}
.group{display:grid;grid-template-columns:29% minmax(0,1fr);align-items:center}
.node{display:grid;gap:1px;width:100%;text-align:left;padding:12px 16px;border:1px solid #ced4da;border-radius:5px}
.node b{font-size:15px}
.node code{font-size:13px;color:var(--muted)}
.external{color:var(--muted);border-style:dashed}
#isolated>div{display:grid;gap:10px;grid-template-columns:repeat(auto-fit,minmax(min(210px,100%),1fr))}

/* The trunk joins each visible branch at its midpoint, even when labels wrap. */
.branches{padding-left:10%;position:relative}
.branches:before,.branch:before,.edge:before,.edge:after{position:absolute;content:"";top:50%;border-top:1px solid var(--line)}
.branches:before{left:0;width:10%}
.branch{position:relative;display:grid;grid-template-columns:54% minmax(0,1fr);align-items:center;padding:6px 0}
.branch:before{top:0;bottom:0;border-top:none;border-left:1px solid var(--line)}
.first:before{top:50%}.last:before{bottom:50%}
.edge{position:relative;display:grid;grid-template-rows:1fr 1fr;text-align:center;gap:8px;padding:0 10px}
.edge:before{left:0;right:0}
.edge:after{right:0;transform:translateY(-50%);border:4px solid transparent;border-left:7px solid var(--line);border-right:0}
.edge code{align-self:end}
.edge small span{white-space:nowrap}
.list .group{align-items:start;padding:10px 0}
.list .branch{padding:4px 0}
.list .branch+.branch{border-top:1px solid var(--border)}
.list .node{border-color:transparent;padding:8px}
.list .branches{padding:0}
.list .edge{gap:0;grid-template-rows:auto;text-align:left;padding-right:36px}
.list .branches:before,.list .branch:before{display:none}
.list .edge:before{left:auto;right:16px;width:15px}
.list .edge:after{right:12px}

.definition{padding:4px 0}
summary{padding:12px 0;font-weight:600;cursor:pointer}
.field,details details{border-top:1px solid var(--border);padding:8px 0}
.field small{display:block}
@media(width <= 980px){
 main{display:block}
 aside{border-right:none;border-bottom:1px solid var(--border)}
 .filters{position:static;height:auto;padding:14px 4vw}
 nav{display:flex;margin-top:10px}
 nav button{flex:none;white-space:nowrap}
 article{padding:22px 4vw}
}
@media(width <= 640px){
 header{padding:8px 4vw;gap:10px;flex-wrap:wrap}
 #language button{padding:6px 9px}
 h1{font-size:19px}
 #stats{font-size:12px}
 .toggle button{padding:6px 10px;font-size:13px}
 .toolbar{padding-bottom:14px;gap:6px}
 .group{display:block;padding:18px 0}
 .node{padding:8px 12px}
 #views:not(.list) .source .node:not(:hover,:focus-visible,[aria-pressed=true]){background:#f1f3f5}
 .branches{padding-left:16px;margin-left:12px;border-left:1px solid var(--line)}
 .branches:before,.branch:before,.edge:before,.edge:after{display:none}
 .branch{grid-template-columns:minmax(0,1fr);gap:6px;padding:14px 0 0}
 .edge{display:block;text-align:left;padding:0}
 .edge:before{display:inline;content:"↳ ";position:static;border:none}
 .edge small{margin-left:8px;font-size:12px}
 .list .branches{border:none;margin-left:0}
 .list .branch{grid-template-columns:1fr 1fr;gap:8px}
 .list .edge{padding:0 24px 0 0}
 .list .edge:before{display:none}
 .list .edge:after{display:block;right:0}
 .list .edge small{display:block;margin:0}
}
.node:is(:hover,:focus-visible,[aria-pressed=true]){
 color:var(--accent);border-color:var(--accent);background:var(--active)
}
.branch:is(:hover,:focus-within),.group:has(.source:is(:hover,:focus-within),[aria-pressed=true]){
 --line:var(--accent);
}
.branch:is(:hover,:focus-within) .edge,.group:has(.source:is(:hover,:focus-within),[aria-pressed=true]) .edge{
 color:var(--accent)
}
.branch:is(:hover,:focus-within) .edge:before{border-top-width:2px}
`;
