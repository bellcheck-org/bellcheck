import "./tour.js";
import * as T from 'three';
import {RoomEnvironment} from 'three/examples/jsm/environments/RoomEnvironment.js';

const canvas=document.querySelector('.stage canvas'), pause=document.querySelector('#motion');
const reduced=matchMedia('(prefers-reduced-motion: reduce)');
function start(){
 const renderer=new T.WebGLRenderer({canvas,alpha:true,antialias:true});
 renderer.setPixelRatio(Math.min(devicePixelRatio,1.75));
 renderer.toneMapping=T.ACESFilmicToneMapping;
 const scene=new T.Scene(), camera=new T.PerspectiveCamera(33,1,.1,60);
 camera.position.set(0,-1.4,9); camera.lookAt(0,0,0);
 const pm=new T.PMREMGenerator(renderer), studio=new RoomEnvironment();
 scene.environment=pm.fromScene(studio,.03).texture;
 studio.dispose(); pm.dispose();
 const bell=new T.Group(); scene.add(bell);
 const material=(color,metalness,roughness)=>new T.MeshStandardMaterial({color,metalness,roughness,envMapIntensity:1.35});
 const metal=material(0x88b7a5,.97,.19), steel=material(0xe3eee7,1,.13);
 const dark=material(0x10271e,.8,.27), lime=material(0xb2ff49,.32,.22);
 lime.emissive.set(0x5fbe09);lime.emissiveIntensity=.65;
 function mesh(g,m,y=0,parent=bell){
   const obj=new T.Mesh(g,m); obj.position.y=y;parent.add(obj);return obj;
 }
 const profile=[[0,1.39],[.26,1.39],[.47,1.33],[.67,1.22],[.86,1.04],[.99,.83],[1.06,.59],[1.09,.29],[1.11,-.1],[1.16,-.43],[1.24,-.66],[1.4,-.9],[1.55,-1.04],[1.6,-1.13],[1.59,-1.23],[1.53,-1.28],[1.42,-1.28],[1.36,-1.19],[1.23,-1],[1.04,-.65],[.92,.1],[.78,.68],[.45,1],[0,1.1]];
 const curve=new T.SplineCurve(profile.reverse().map(p=>new T.Vector2(...p)));
 mesh(new T.LatheGeometry(curve.getPoints(120),128),metal);
 function rim(radius,width,y,m){
  mesh(new T.TorusGeometry(radius,width,18,128),m,y).rotation.x=Math.PI/2;
 }
 rim(1.594,.033,-1.15,lime); rim(1.46,.025,-.96,steel);
 rim(1.24,.019,-.65,dark);rim(1.225,.012,-.61,steel);
 rim(.3,.085,1.4,steel);
 mesh(new T.TorusGeometry(.27,.091,28,80),steel,1.61);
 const clapper=new T.Group();bell.add(clapper);
 mesh(new T.CylinderGeometry(.09,.09,1.25,24),dark,-.7,clapper);
 mesh(new T.SphereGeometry(.36,48,32),lime,-1.39,clapper);
 const badge=new T.Group();bell.add(badge);badge.position.set(0,.1,1.06);
 badge.rotation.x=-.09;
 for(const [r,z,m] of [[.56,0,steel],[.52,.036,dark]]){
   const d=mesh(new T.CylinderGeometry(r,r,.115,96),m,0,badge);
   d.rotation.x=Math.PI/2;d.position.z=z;
 }
 const check=new T.Shape();
 check.moveTo(-.335,.006);for(const pt of [[-.245,.10],[-.082,-.064],[.239,.263],[.34,.166],[-.082,-.268]])check.lineTo(...pt);
 check.closePath();
 mesh(new T.ExtrudeGeometry(check,{depth:.038,bevelSegments:4,bevelSize:.012,bevelThickness:.01}),lime,0,badge).position.z=.097;
 const light=new T.DirectionalLight(0xc9ffac,3);light.position.set(-4,5,3);scene.add(light);
 const orbit=new T.Group();scene.add(orbit);orbit.rotation.z=.32;
 for(let i=0;i<3;i++){
   const ring=mesh(new T.TorusGeometry(2.3+i*.104,.005,6,160),new T.MeshBasicMaterial({color:0xbafa86,transparent:true,opacity:.68-i*.19}),0,orbit);
   ring.rotation.x=1.97+i*.042;
 }
 const dot=mesh(new T.SphereGeometry(.064,20,16),lime,0,orbit);
 let x=0,y=0,tx=0,ty=0,t=0,last=0,id,visible=true,playing=!reduced.matches;
 function draw(now=0){
   const dt=Math.min((now-last)/1000,.055);last=now;
   if(playing){t+=dt;x+=(tx-x)*.065;y+=(ty-y)*.065}
   bell.rotation.set(-.11+y*.18,-.33+.27*Math.sin(t*.66)+x*.56,.23+.11*Math.sin(t*1.42));
   bell.position.y=.11*Math.sin(t*1.42);
   clapper.rotation.z=.13*Math.sin(t*1.42-.7);
   dot.position.set(2.3*Math.cos(t*.48),-.894*Math.sin(t*.48),2.12*Math.sin(t*.48));
   renderer.render(scene,camera);
 }
 function frame(now){if(now-last>30)draw(now);id=requestAnimationFrame(frame)}
 function update(){
   cancelAnimationFrame(id);draw();
   pause.setAttribute("aria-pressed",String(playing));
   pause.textContent=playing?'Ⅱ  Pause motion':'▷  Play motion';
   if(playing&&visible&&!document.hidden)id=requestAnimationFrame(frame);
 }
 canvas.onpointermove=e=>{const r=canvas.getBoundingClientRect();tx=2*(e.clientX-r.left)/r.width-1;ty=2*(e.clientY-r.top)/r.height-1};
 canvas.onpointerleave=()=>{tx=ty=0};
 pause.onclick=()=>{playing=!playing;update()};
 reduced.onchange=()=>{playing=!reduced.matches;update()};
 document.addEventListener('visibilitychange',update);
 new IntersectionObserver(([entry])=>{visible=entry.isIntersecting;update()}).observe(canvas);
 function size(){const {clientWidth:w,clientHeight:h}=canvas;renderer.setSize(w,h,false);camera.aspect=w/h;camera.updateProjectionMatrix();draw()}
 new ResizeObserver(size).observe(canvas);size();update();
 canvas.parentElement.classList.add('loaded');
}
try{start()}catch(error){console.warn('Using static preview',error)}
