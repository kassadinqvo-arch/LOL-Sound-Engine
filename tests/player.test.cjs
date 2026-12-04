const {test}=require('node:test');
const assert=require('node:assert/strict');
const {chromium}=require('playwright');
const http=require('node:http');
const fs=require('node:fs');
const crypto=require('node:crypto');
const html=fs.readFileSync('web/Sound_Player.html');
function wave(){
 const rate=16000,n=rate*12,b=Buffer.alloc(44+n*2);
 b.write('RIFF');b.writeUInt32LE(b.length-8,4);b.write('WAVEfmt ',8);b.writeUInt32LE(16,16);b.writeUInt16LE(1,20);b.writeUInt16LE(1,22);b.writeUInt32LE(rate,24);b.writeUInt32LE(rate*2,28);b.writeUInt16LE(2,32);b.writeUInt16LE(16,34);b.write('data',36);b.writeUInt32LE(n*2,40);
 for(let i=0;i<n;i++)b.writeInt16LE(Math.round(2000*Math.sin(i*2*Math.PI*440/rate)),44+i*2);
 return b;
}
for(const native of [false,true])test(native?'native playback fallback':'Web Audio playback and reconnect', {timeout:45000},async()=>{
 const wav=wave(),sockets=new Set();let connections=0;
 const server=http.createServer((req,res)=>{
 if(req.url==='/player'){res.setHeader('Content-Type','text/html');res.end(html);}
 else if(req.url.startsWith('/background-audio/')){res.setHeader('Content-Type','audio/wav');res.end(wav);}
 else{res.statusCode=404;res.end();}
 });
 const snapshot={epoch:'test',active:true,track_id:'tone',gain:0.6,fade_ms:200};
 function send(socket,s){const b=Buffer.from(JSON.stringify(s));assert.ok(b.length<126);socket.write(Buffer.concat([Buffer.from([129,b.length]),b]));}
 server.on('upgrade',(req,socket)=>{const key=crypto.createHash('sha1').update(req.headers['sec-websocket-key']+'258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest('base64');socket.write('HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: '+key+'\r\n\r\n');sockets.add(socket);connections++;socket.on('error',()=>{});socket.on('close',()=>sockets.delete(socket));socket.on('data',()=>{});send(socket,snapshot);});
 await new Promise(r=>server.listen(0,'127.0.0.1',r));
 let browser;
 try{
 browser=await chromium.launch({args:['--autoplay-policy=no-user-gesture-required']});
 const page=await browser.newPage();
 if(native)await page.addInitScript(()=>{window.AudioContext=undefined;window.webkitAudioContext=undefined;});
 await page.goto('http://127.0.0.1:'+server.address().port+'/player');
 await page.waitForFunction(()=>audio.currentTime>0.4&&!audio.paused&&Math.abs(currentLevel()-0.6)<0.02);
 assert.equal(await page.evaluate(()=>Boolean(gain)),!native);
 const before=await page.evaluate(()=>audio.currentTime);
 for(const socket of sockets)socket.destroy();
 await page.waitForFunction(t=>audio.currentTime>t+1.8,before);
 assert.ok(connections>=2);
 for(const socket of sockets)send(socket,{...snapshot,gain:0.12});
 await page.waitForFunction(()=>Math.abs(currentLevel()-0.12)<0.02);
 assert.ok(await page.evaluate(()=>audio.currentTime)>before);
 for(const socket of sockets)send(socket,{...snapshot,active:false,gain:0});
 await page.waitForFunction(()=>audio.paused&&track===null);
 }finally{if(browser)await browser.close();for(const socket of sockets)socket.destroy();await new Promise(r=>server.close(r));}
});
