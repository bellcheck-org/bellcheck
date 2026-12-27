import * as T from 'three';
import {RoundedBoxGeometry} from 'three/examples/jsm/geometries/RoundedBoxGeometry.js';
import {RoomEnvironment} from 'three/examples/jsm/environments/RoomEnvironment.js';

function makeModels(canvas) {
  const renderer = new T.WebGLRenderer({canvas, alpha:true, antialias:true});
  renderer.setPixelRatio(Math.min(devicePixelRatio, 1.75));
  renderer.toneMapping = T.ACESFilmicToneMapping;
  const scene = new T.Scene();
  const pm = new T.PMREMGenerator(renderer), room = new RoomEnvironment();
  scene.environment = pm.fromScene(room, .025).texture;
  room.dispose();
  pm.dispose();
  const camera = new T.PerspectiveCamera(34, 1, .1, 50);
  camera.position.z = 8;
  const key = new T.DirectionalLight(0xe5ffce, 2.2);
  key.position.set(-3, 6, 4);
  scene.add(key);
  const models = [0,1,2].map(() => new T.Group());
  scene.add(...models);
  const [chip,stack,report] = models;
  const surface = (color, metalness, roughness) =>
    new T.MeshStandardMaterial({color, metalness, roughness, envMapIntensity:1.3});
  const alloy = surface(0xadcfc3, .97, .17), graphite = surface(0x112822, .75, .3);
  const neon = surface(0xb8fa59, .28, .22), silver = surface(0xf3faf6, .88, .24);
  neon.emissive.setHex(0x509c12);
  function box(parent,mat,x,y,z,w,h,d,r=.04) {
    const item = new T.Mesh(new RoundedBoxGeometry(w,h,d,3,r),mat);
    item.position.set(x,y,z);
    parent.add(item);
    return item;
  }
  // A machined processor with contacts and a raised terminal prompt.
  box(chip,alloy,0,0,0,2.64,2.64,.4,.16);
  box(chip,graphite,0,0,.2,2.38,2.38,.16,.1);
  for(let side=0;side<4;side++){
    const pins = new T.Group();
    pins.rotation.z=side*Math.PI/2;
    chip.add(pins);
    for(let n=-4;n<=4;n++) box(pins,silver,n*.241,1.42,0,.122,.34,.15);
  }
  for(const sign of [-1,1]) box(chip,neon,-.46,sign*.214,.32,.73,.16,.12).rotation.z=-sign*.72;
  box(chip,neon,.45,-.42,.32,.74,.16,.12);
  // Three separated layers reveal the contract interface.
  const layers = [-1,0,1].map(i=>{
    const layer = new T.Group();
    stack.add(layer);
    box(layer,alloy,0,0,0,2.52,.33,2.52,.14);
    box(layer,graphite,0,.16,0,2.32,.08,2.32);
    box(layer,neon,0,0,0,2.54,.065,2.54);
    for(const x of [-.89,-.64,-.39])box(layer,graphite,x,-.084,1.25,.12,.06,.05);
    return layer;
  });
  box(layers[2],neon,0,.22,0,.86,.07,.86).rotation.y=Math.PI/4;
  // A report with three independently animated result bars.
  box(report,alloy,0,0,0,2.52,3.14,.28,.13);
  box(report,graphite,0,0,.15,2.32,2.94,.12,.09);
  box(report,silver,0,1.41,.27,1.04,.35,.2,.08);
  const bars=[1.43,1.11,1.29].map((w,i)=>{
    const y=.7-i*.56;
    box(report,neon,-.84,y,.25,.19,.19,.1);
    return box(report,silver,0,y,.25,w,.13,.08);
  });
  box(report,neon,0,-1.03,.24,1.86,.065,.065);
  function resize(){
    const w=canvas.clientWidth,h=canvas.clientHeight;
    renderer.setSize(w,h,false);
    camera.aspect=w/h;
    camera.position.z=8/Math.min(1,camera.aspect);
    camera.updateProjectionMatrix();
  }
  return {resize,draw(position,time,tilt){
    models.forEach((m,i)=>{
      const delta=T.MathUtils.euclideanModulo(i-position+1.5,3)-1.5;
      m.visible=Math.abs(delta)<.998;
      m.position.set(delta*5.8,.085*Math.sin(time*1.65),-Math.abs(delta)*2);
      m.rotation.set(i===1?.47:.21,(i===1?.72:-.32)+Math.sin(time*.83)*.22+delta*1.3+tilt,i===1?0:-.12);
    });
    layers.forEach((layer,i)=>layer.position.y=(i-1)*(.79+.115*Math.sin(time*1.9)));
    bars.forEach((bar,i)=>{
      bar.scale.x=.85+.15*Math.sin(time*2+i);
      bar.position.x=-.55+bar.geometry.parameters.width*bar.scale.x/2;
    });
    renderer.render(scene,camera);
  }};
}

const tour=document.querySelector('#tour');
const canvas=tour.querySelector('canvas');
const panels=[...tour.querySelectorAll('article')];
const buttons=[...tour.querySelectorAll('.selectors button')];
const cycle=tour.querySelector('#cycle');
const reduced=matchMedia('(prefers-reduced-motion: reduce)');
let view;
try {
  view=makeModels(canvas);
  view.resize();
  view.draw(0,0,0);
  canvas.parentElement.classList.add('ready');
} catch(error) { console.warn('Static workflow preview',error); view=null; }

let current=0, position=0, destination=0, elapsed=0, time=0, tilt=0, pointer=0;
let playing=!reduced.matches, visible=false, last=0, frameId;
function render(){
  const index=T.MathUtils.euclideanModulo(current,panels.length);
  if(!view){
    const image=tour.querySelector('.visual img');
    image.src=new URL('workflow-'+index+'.png', image.src).href;
  }
  panels.forEach((panel,i)=>{
    panel.hidden=i!==index;
    buttons[i].setAttribute('aria-pressed',String(i===index));
  });
  tour.querySelector('.plate').textContent='0'+(index+1)+' / '+buttons[index].textContent.toUpperCase();
  cycle.textContent=playing?'Ⅱ Pause':'▷ Play';
  tour.querySelector('.steps').setAttribute('aria-live',playing?'off':'polite');
}
function select(step,manual=true){
  if(manual)playing=false;
  current+=step;
  destination=current;
  elapsed=0;
  if(reduced.matches || !view)position=destination;
  render();
  schedule();
}
function tick(now){
  frameId=null;
  const dt=Math.min(.06,(now-last)/1000);
  if(dt<.031){schedule();return}
  last=now;
  if(playing){
    elapsed+=dt;
    time+=dt;
    tilt+=(pointer-tilt)*.09;
    if(elapsed>7)select(1,false);
  }
  position+=(destination-position)*(1-Math.exp(-7*dt));
  if(Math.abs(position-destination)<.002)position=destination;
  view?.draw(position,time,tilt);
  if(playing || position!==destination)schedule();
}
function schedule(){
  if(!frameId && visible && !document.hidden)frameId=requestAnimationFrame(tick);
}
new IntersectionObserver(([entry])=>{
  visible=entry.isIntersecting;
  if(!visible){ cancelAnimationFrame(frameId); frameId=null; }
  else schedule();
}).observe(tour);
new ResizeObserver(()=>{view?.resize();view?.draw(position,time,tilt)}).observe(canvas);
document.addEventListener('visibilitychange',schedule);
buttons.forEach((b,i)=>b.onclick=()=>select(T.MathUtils.euclideanModulo(i-current+1,3)-1));
tour.querySelector('#prev').onclick=()=>select(-1);
tour.querySelector('#next').onclick=()=>select(1);
cycle.onclick=()=>{playing=!playing;elapsed=0;render();schedule()};
tour.onkeydown=e=>{
  if(e.key==='ArrowRight'||e.key==='ArrowLeft'){
    e.preventDefault();
    select(e.key==='ArrowRight'?1:-1);
    buttons[T.MathUtils.euclideanModulo(current,3)].focus({preventScroll:true});
  }
};
tour.querySelector('.steps').onfocusin=()=>{playing=false;render()};
let origin;
canvas.onpointerdown=e=>{origin=e.clientX;canvas.setPointerCapture(e.pointerId)};
canvas.onpointerup=e=>{
  if(Math.abs(e.clientX-origin)>38)select(e.clientX<origin?1:-1);
  origin=undefined;
};
canvas.onpointercancel=()=>{origin=undefined};
canvas.onpointermove=e=>{pointer=(e.offsetX/canvas.clientWidth-.5)*.65};
canvas.onpointerleave=()=>{pointer=0};
reduced.addEventListener('change',()=>{playing=!reduced.matches;select(0,false)});
tour.querySelector('.controls').hidden=false;
render();

const observer=new IntersectionObserver(entries=>{
  for(const entry of entries)if(entry.isIntersecting){
    entry.target.classList.add('entered');
    observer.unobserve(entry.target);
  }
});
document.querySelectorAll('.block>div:not(#tour),.results>div,.closing .wrap').forEach(el=>observer.observe(el));
