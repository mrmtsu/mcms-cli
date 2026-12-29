
const find = selector => document.querySelector(selector);
const all = selector => [...document.querySelectorAll(selector)];
const search = find('input');
let focusId = document.body.dataset.focus;
const messages = /*messages*/{};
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
  for (const id of ['plus','minus']) find('#'+id).setAttribute('aria-label',text(id));
  update();
}
function update() {
  const query = search.value.toLowerCase().trim();
  const matches = element => {
    const name = element.firstElementChild?.textContent ?? element.textContent;
    return [name,element.dataset.id].some(value=>value?.toLowerCase().includes(query));
  };
  let incoming=0, outgoing=0, self=0, count=0;
  const refs={incoming:[],outgoing:[],self:[]};
  const visible = new Set();
  const external = new Set(all("nav .external").map(button=>button.dataset.id));
  for (const section of all('.group')) {
    const from = section.dataset.source;
    const sourceMatches = matches(section.querySelector('.source button'));
    let shown = false;
    for (const row of section.querySelectorAll('.branch')) {
      const to = row.dataset.target;
      row.hidden = !!(focusId && focusId!==from && focusId!==to) ||
        !(sourceMatches || matches(row.querySelector('button')) || matches(row.querySelector('code')));

      if(row.hidden) continue;
      shown=true;
      if(focusId)refs[from===to?'self':from===focusId?'outgoing':'incoming'].push(row);
      visible.add(from);
      visible.add(to);
      count++;
      if(from===to) self++;
      else if(from===focusId) outgoing++;
      else incoming++;
    }
    section.hidden = !shown;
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
  find('#inspector').hidden=!focusId;
  for(const graph of all('#network')) {
    graph.hidden=find('#list').getAttribute('aria-pressed')==='true'||(count===0&&!!query);
  }
  if(focusId){
    const panel=find('#references');
    panel.replaceChildren();
    for(const [key,items] of Object.entries(refs)){
      if(!items.length)continue;
      const title=document.createElement('h2');
      title.textContent=text(key);
      panel.append(title);
      for(const row of items){
        const from=row.closest('.group').dataset.source;
        const target=row.dataset.target;
        const entry=document.createElement(key==='self'?'div':'button');
        if(key!=='self')entry.onclick=()=>selectApi(key==='incoming'?from:target);
        const path=document.createElement('code');
        path.textContent=from+'.'+row.querySelector('code').textContent+' → '+target;
        entry.append(path,row.querySelector('.edge small').cloneNode(true));
        panel.append(entry);
      }
    }
  }
  highlight(focusId);
  const missing = [...visible].filter(id=>external.has(id)).length;
  const included = visible.size-missing;
  const ja = document.documentElement.lang==='ja';
  const stats=[];
  if(focusId) {
    const partial=!!document.body.dataset.focus||!!query;
    if(!partial||incoming) stats.push(ja?'参照元 '+incoming+'件':incoming+' incoming');
    if(external.has(focusId)) stats.push(text('outside'));
    else {
      if(!partial||outgoing) stats.push(ja?'参照先 '+outgoing+'件':outgoing+' outgoing');
      if(self) stats.push(ja?'自己参照 '+self+'件':self+' self');
    }
    if(!stats.length) stats.push(text('isolated'));
  } else {
    stats.push(ja?'API '+included+'件':included+(included===1?' API':' APIs'));
    if(missing) stats.push(ja?'取得対象外 '+missing+'件':missing+' outside scope');
    stats.push(ja?'参照 '+count+'件':count+(count===1?' reference':' references'));
  }
  find('#stats').textContent=stats.join(' · ');
}
function selectApi(id){
  focusId=id;
  search.value='';
  update();
  find('nav [aria-pressed=true]').scrollIntoView({block:'nearest',inline:'nearest'});
  find('h1').focus({preventScroll:true});
  find('.filters').scrollTop=0;
  find('#inspector').scrollTop=0;
  const vertex=vertices.find(button=>button.dataset.id===id);
  if(vertex)vertex.scrollIntoView({block:'nearest',inline:'nearest'});
  window.scrollTo(0,0);
}
for(const button of all('button[data-id]')) button.onclick=()=>selectApi(button.dataset.id);
find('#clear').onclick=()=>selectApi('');
document.onkeydown=e=>{if(e.key==='Escape'&&focusId&&e.target!==search)selectApi('')};
for(const button of all('.toggle button')) button.onclick=()=>{
  find('#rows').hidden=button.id!=='list';
  for(const item of all('.toggle button')) item.setAttribute('aria-pressed',String(item===button));
  update();
};
// Keep layout fixed as filters change. The list supplies the full paths and constraints.
const rows=all('.branch');
const vertices=all('.vertex button');
function highlight(id){
  const near=new Set();
  const matches=new Set();
  for(const row of rows){
    const from=row.closest('.group').dataset.source;
    const to=row.dataset.target;
    if(id && id!==focusId ? id===from||id===to : !row.hidden){
      matches.add(row.dataset.index);
      near.add(from);
      near.add(to);
    }
  }
  const filtered=!!id||!!search.value.trim();
  for(const link of all('[data-link]')){
    const active=matches.has(link.dataset.link);
    link.classList.toggle('dim',filtered&&!active);
    link.classList.toggle('active',filtered&&active);
  }
  for(const button of vertices){
    button.classList.toggle('dim',filtered&&!near.has(button.dataset.id)&&button.dataset.id!==id);
  }
}
for(const button of vertices){
  button.onmouseenter=()=>highlight(button.dataset.id);
  button.onmouseleave=()=>highlight(focusId);
  button.onfocus=()=>highlight(button.dataset.id);
  button.onblur=()=>highlight(focusId);
}
for(const viewport of all('#viewport')){
  const canvas=find('#canvas'), paper=find('#paper');
  let zoom=1,mode='',drag;
  function resize(factor=1){
    if(!viewport.clientWidth)return;
    const next=viewport.clientWidth<560?'narrow':'wide';
    if(mode!==next){
      mode=next;
      zoom=1;
      for(const vertex of all('.vertex')) vertex.style.cssText=vertex.dataset[mode];
    }
    const svg=canvas.querySelector('.'+mode);
    const w=svg.width.baseVal.value,h=svg.height.baseVal.value;
    const available=viewport.clientWidth;
    const height=Math.min(innerHeight*0.62,680);
    const fit=Math.min(1.15,available/w,height/h);
    const previous=zoom;
    zoom=factor===0?1:Math.max(1,Math.min(zoom*factor,3/fit));
    const scale=fit*zoom;
    const x=(viewport.scrollLeft+available/2)/Math.max(available,paper.offsetWidth);
    const y=(viewport.scrollTop+viewport.clientHeight/2)/Math.max(1,paper.offsetHeight);
    viewport.style.height=Math.min(height,Math.max(290,h*fit))+'px';
    paper.style.width=w*scale+'px';
    paper.style.height=h*scale+'px';
    canvas.style.transform='scale('+scale+')';
    canvas.dataset.mode=mode;
    find('#minus').disabled=zoom<=1;
    find('#plus').disabled=scale>=2.999;
    if(zoom!==previous){
      viewport.scrollLeft=x*paper.offsetWidth-available/2;
      viewport.scrollTop=y*paper.offsetHeight-viewport.clientHeight/2;
    }
  }
  find('#fit').onclick=()=>resize(0);
  find('#plus').onclick=()=>resize(1.4);
  find('#minus').onclick=()=>resize(1/1.4);
  find('#paths').onchange=e=>canvas.classList.toggle('quiet',!e.target.checked);
  viewport.onpointerdown=e=>{
    if(e.pointerType!=='mouse'||e.button!==0||e.target.closest('button'))return;
    drag={x:e.clientX+viewport.scrollLeft,y:e.clientY+viewport.scrollTop};
    viewport.setPointerCapture(e.pointerId);
  };
  viewport.onpointermove=e=>{
    if(!drag)return;
    viewport.scrollLeft=drag.x-e.clientX;
    viewport.scrollTop=drag.y-e.clientY;
  };
  viewport.onlostpointercapture=()=>{drag=null};
  new ResizeObserver(()=>requestAnimationFrame(()=>resize())).observe(viewport);
  window.addEventListener('resize',()=>resize());
}
search.oninput=update;
for(const button of all('#language button')) button.onclick=()=>setLanguage(button.lang);
const preferred=navigator.languages?.length?navigator.languages:[navigator.language];
setLanguage(preferred.map(tag=>tag.toLowerCase().split('-')[0]).find(lang=>lang==='ja'||lang==='en')||'en');
