// Record DMX frames from the LightViz bridge WebSocket (ws://localhost:7777) to JSONL.
// usage: node capture.cjs out.jsonl seconds
const path=require('path');
const { WebSocket } = require(path.join(process.env.HOME,'Documents/lightviz/node_modules/ws'));
const fs=require('fs');
const [out,secs]=process.argv.slice(2);
const f=fs.createWriteStream(out);
const ws=new WebSocket('ws://localhost:7777');
let n=0,t0=Date.now();
ws.on('open',()=>console.log('capture connected'));
ws.on('error',e=>console.log('ws error',e.message));
ws.on('message',(data)=>{
  const buf=Buffer.isBuffer(data)?data:Buffer.from(data);
  if(buf.length<2) return;
  const count=buf.readUInt16LE(0);let p=2;const u={};
  for(let i=0;i<count;i++){const uni=buf.readUInt16LE(p);p+=2;u[uni]=Array.from(buf.subarray(p,p+512));p+=512;}
  f.write(JSON.stringify({t:Date.now(),u})+'\n');n++;
});
setTimeout(()=>{console.log('frames',n);ws.close();f.end();process.exit(0)},(+secs)*1000);
