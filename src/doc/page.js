(function(){
var links={};document.querySelectorAll(".toc a[href^='#']").forEach(function(a){links[a.getAttribute("href").slice(1)]=a});
var cur=null;function mark(id){var a=links[id];if(!a||a===cur)return;if(cur)cur.removeAttribute("aria-current");a.setAttribute("aria-current","true");cur=a;
var n=a.closest(".toc");if(!n||n.scrollHeight<=n.clientHeight)return;var r=a.getBoundingClientRect(),nr=n.getBoundingClientRect();if(r.top<nr.top+80||r.bottom>nr.bottom-20)n.scrollTop+=r.top-nr.top-nr.height/2}
var secs=[].slice.call(document.querySelectorAll("main section[id]")).filter(function(s){return links[s.id]});
function here(){var lo=0,hi=secs.length-1,at=-1;while(lo<=hi){var m=(lo+hi)>>1;if(secs[m].getBoundingClientRect().top<=120){at=m;lo=m+1}else hi=m-1}if(at>=0)mark(secs[at].id)}
var top=document.querySelector(".totop");function scrolled(){here();top.hidden=scrollY<innerHeight*1.5}
var queued=false;addEventListener("scroll",function(){if(!queued){queued=true;requestAnimationFrame(function(){queued=false;scrolled()})}},{passive:true});scrolled();

function fold(s){return s.toLowerCase().normalize("NFD").replace(/[̀-ͯ]/g,"")}
var index=[];
document.querySelectorAll("code.anchor[id^='rc-']").forEach(function(c){var tr=c.closest("tr");index.push({g:"Scripts",n:c.textContent,id:c.id,sub:tr?[].slice.call(tr.cells,1).filter(function(td,i){return i===0||i===3}).map(function(td){return td.textContent.trim()}).join(" · "):""})});
document.querySelectorAll(".card.dataset tr[id]").forEach(function(tr){index.push({g:"Columns",n:tr.cells[0].textContent,id:tr.id,sub:tr.closest(".card").querySelector("h3").textContent,c:tr.cells[2]?fold(tr.cells[2].textContent):""})});
index.forEach(function(e){e.f=fold(e.n)});
var q=document.getElementById("toc-q"),none=document.querySelector(".toc-none"),hits=document.querySelector(".toc-hits"),LIMIT=40;
function hit(e,v){var a=document.createElement("a");a.href="#"+e.id;var c=document.createElement("code"),i=e.f.indexOf(v);
if(i>=0){c.append(e.n.slice(0,i));var m=document.createElement("mark");m.textContent=e.n.slice(i,i+v.length);c.append(m,e.n.slice(i+v.length))}else c.textContent=e.n;
var s=document.createElement("small");s.textContent=e.sub;a.append(c,s);return a}
function search(){var v=fold(q.value.trim()),any=false;
document.querySelectorAll(".toc-list>li").forEach(function(li){var n=0;li.querySelectorAll("li").forEach(function(s){var ok=!v||fold(s.firstChild.dataset.q).indexOf(v)>=0;s.hidden=!ok;if(ok)n++});
var own=!v||fold(li.firstChild.textContent).indexOf(v)>=0;li.hidden=!(own||n);if(!li.hidden)any=true});
hits.replaceChildren();if(v){var groups={};index.forEach(function(e){var r=e.f.indexOf(v)===0?0:e.f.indexOf(v)>0?1:e.c&&e.c.indexOf(v)>=0?2:-1;if(r<0)return;(groups[e.g]=groups[e.g]||[]).push({e:e,r:r})});
["Scripts","Columns"].forEach(function(g){var l=groups[g];if(!l)return;l.sort(function(a,b){return a.r-b.r||a.e.n.length-b.e.n.length});
var box=document.createElement("div");box.className="hits-g";var h=document.createElement("div");h.className="hits-h";h.textContent=g;var c=document.createElement("span");c.textContent=l.length;h.append(c);box.append(h);
l.slice(0,LIMIT).forEach(function(x){box.append(hit(x.e,v))});if(l.length>LIMIT){var m=document.createElement("p");m.className="more";m.textContent="and "+(l.length-LIMIT)+" more: narrow the search.";box.append(m)}
hits.append(box);any=true})}
hits.hidden=!hits.firstChild;none.hidden=any}
q.addEventListener("input",search);
q.addEventListener("keydown",function(e){if(e.key==="Escape"){q.value="";search();q.blur()}else if(e.key==="Enter"){var a=document.querySelector(".toc-list li li:not([hidden])>a")||hits.querySelector("a")||document.querySelector(".toc-list>li:not([hidden])>a");if(a){e.preventDefault();go(a.getAttribute("href").slice(1))}}});
addEventListener("keydown",function(e){var t=e.target;if(t.closest&&t.closest("input,textarea,select,dialog"))return;
if((e.key==="/"&&!e.ctrlKey&&!e.metaKey&&!e.altKey)||(e.key==="k"&&(e.ctrlKey||e.metaKey))){e.preventDefault();q.focus();q.select()}});

var gapf=document.querySelector(".gapf");
function setGap(g){if(!gapf)return;gapf.querySelectorAll(".seg-btn").forEach(function(b){b.setAttribute("aria-pressed",b.dataset.gap===g)});
gapf.parentNode.querySelectorAll(":scope>.card").forEach(function(c){c.hidden=!!g&&(" "+(c.dataset.gaps||"")+" ").indexOf(" "+g+" ")<0})}
if(gapf){gapf.hidden=false;gapf.addEventListener("click",function(e){var b=e.target.closest(".seg-btn");if(b)setGap(b.dataset.gap)});
document.querySelectorAll("a.stat").forEach(function(a){var t=document.getElementById(a.getAttribute("href").slice(1));if(t&&t.contains(gapf))a.addEventListener("click",function(){setGap(a.dataset.gap||"")})})}
function reveal(el){var moved=false;if(el.closest(".card[hidden]")){setGap("");moved=true}var d=el.closest("details:not([open])");if(d){d.open=true;moved=true}return moved}
function go(id){var el=document.getElementById(id);if(!el)return;reveal(el);if(location.hash==="#"+id)el.scrollIntoView();else location.hash=id}
function arrived(){var el=location.hash&&document.getElementById(decodeURIComponent(location.hash.slice(1)));if(el&&reveal(el))el.scrollIntoView()}
addEventListener("hashchange",arrived);arrived();

document.addEventListener("click",function(e){var g=e.target.closest&&e.target.closest(".fig [data-ref]");if(g)go(g.dataset.ref)});
var dlg=document.getElementById("viewer"),stage=dlg.querySelector(".v-stage"),pane=dlg.querySelector(".v-pane"),pct=dlg.querySelector(".v-pct"),k=1,x=0,y=0,W=1,H=1,drag=null;
function apply(){pane.style.transform="translate("+x+"px,"+y+"px) scale("+k+")";pct.textContent=Math.round(k*100)+" %"}
function fit(){var w=stage.clientWidth,h=stage.clientHeight;k=Math.min(1,(w-48)/W,(h-48)/H);x=(w-W*k)/2;y=(h-H*k)/2;apply()}
function zoom(f,cx,cy){var nk=Math.max(.05,Math.min(4,k*f));if(cx==null){cx=stage.clientWidth/2;cy=stage.clientHeight/2}x=cx-(cx-x)*nk/k;y=cy-(cy-y)*nk/k;k=nk;apply()}
function view(svg,title){var c=svg.cloneNode(true);c.removeAttribute("style");W=parseFloat(c.getAttribute("width"))||1;H=parseFloat(c.getAttribute("height"))||1;
pane.replaceChildren(c);dlg.querySelector(".v-title").textContent=title;dlg.showModal();fit()}
dlg.querySelector(".v-close").addEventListener("click",function(){dlg.close()});
dlg.addEventListener("click",function(e){if(e.target===dlg)dlg.close()});
dlg.querySelector(".v-tools").addEventListener("click",function(e){var b=e.target.closest("button");if(!b)return;if(b.dataset.z==="fit")fit();else zoom(b.dataset.z==="in"?1.25:.8)});
dlg.addEventListener("keydown",function(e){if(e.key==="+"||e.key==="=")zoom(1.25);else if(e.key==="-")zoom(.8);else if(e.key==="0")fit()});
stage.addEventListener("wheel",function(e){e.preventDefault();var r=stage.getBoundingClientRect(),d=e.deltaY*(e.deltaMode===1?16:1);zoom(Math.exp(-d*(e.ctrlKey?.01:.0015)),e.clientX-r.left,e.clientY-r.top)},{passive:false});
stage.addEventListener("pointerdown",function(e){if(e.button)return;drag={x:e.clientX,y:e.clientY,ox:x,oy:y,moved:false,ref:e.target.closest("[data-ref]")};try{stage.setPointerCapture(e.pointerId)}catch(_){}});
stage.addEventListener("pointermove",function(e){if(!drag)return;var dx=e.clientX-drag.x,dy=e.clientY-drag.y;if(!drag.moved&&Math.abs(dx)+Math.abs(dy)<5)return;drag.moved=true;stage.classList.add("dragging");x=drag.ox+dx;y=drag.oy+dy;apply()});
stage.addEventListener("pointerup",function(){var d=drag;drag=null;stage.classList.remove("dragging");if(d&&!d.moved&&d.ref){dlg.close();go(d.ref.dataset.ref)}});
stage.addEventListener("pointercancel",function(){drag=null;stage.classList.remove("dragging")});
var FULL='<svg width="13" height="13" viewBox="0 0 16 16" aria-hidden="true"><path d="M2.5 6V2.5H6M10 2.5h3.5V6M13.5 10v3.5H10M6 13.5H2.5V10" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/></svg>';
document.querySelectorAll(".frame").forEach(function(f){var svg=f.querySelector(".fig svg");if(!svg)return;
var cap=f.querySelector("figcaption,summary>span"),card=f.closest(".card"),title=cap?cap.textContent:card?card.querySelector("h3").textContent:document.title;
var b=document.createElement("button");b.type="button";b.className="full";b.innerHTML=FULL+"<span>Full screen</span>";b.title="Open the picture full screen";
b.addEventListener("click",function(e){e.preventDefault();e.stopPropagation();view(svg,title)});
var head=f.querySelector("figcaption,summary");if(head)head.insertBefore(b,head.querySelector(".hint"));else{b.classList.add("float");f.append(b)}});

function copy(t){if(navigator.clipboard&&isSecureContext)return navigator.clipboard.writeText(t);
return new Promise(function(ok,ko){var a=document.createElement("textarea");a.value=t;a.style.position="fixed";a.style.opacity="0";document.body.append(a);a.select();var done=document.execCommand("copy");a.remove();done?ok():ko()})}
var COPY='<svg width="13" height="13" viewBox="0 0 16 16" aria-hidden="true"><rect x="5.5" y="5.5" width="8" height="8" rx="1.6" fill="none" stroke="currentColor" stroke-width="1.3"/><path d="M10.5 3.5v-.4A1.6 1.6 0 0 0 8.9 1.5H3.1a1.6 1.6 0 0 0-1.6 1.6v5.8a1.6 1.6 0 0 0 1.6 1.6h.4" fill="none" stroke="currentColor" stroke-width="1.3"/></svg>',
DONE='<svg width="13" height="13" viewBox="0 0 16 16" aria-hidden="true"><path d="m3 8.4 3.2 3.1L13 4.6" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>';
function copier(t){var b=document.createElement("button");b.type="button";b.className="copy";b.innerHTML=COPY;b.title="Copy « "+t+" »";b.setAttribute("aria-label",b.title);
b.addEventListener("click",function(e){e.preventDefault();e.stopPropagation();copy(t).then(function(){b.innerHTML=DONE;b.classList.add("done");setTimeout(function(){b.innerHTML=COPY;b.classList.remove("done")},1400)},function(){})});return b}
document.querySelectorAll(".card.dataset .card-head h3").forEach(function(h){h.append(copier(h.textContent))});
document.querySelectorAll(".fields dd>code:only-child").forEach(function(c){c.after(copier(c.textContent))});

var root=document.documentElement;document.getElementById("theme").addEventListener("click",function(){var dark=root.dataset.theme?root.dataset.theme==="dark":matchMedia("(prefers-color-scheme: dark)").matches;
root.dataset.theme=dark?"light":"dark";try{localStorage.setItem("legato-doc-theme",root.dataset.theme)}catch(e){}});
})();
