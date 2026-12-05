const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs/promises');
const os=require('node:os');
const path=require('node:path');
const http=require('node:http');
const {spawn}=require('node:child_process');
const vm=require('node:vm');
const fsSync=require('node:fs');
const {chromium}=require('playwright');
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
async function eventually(fn,ms=15000){
 const until=Date.now()+ms;let last;
 while(Date.now()<until){try{const value=await fn();if(value)return value;}catch(e){last=e;}await sleep(100);}
 throw new Error('condition timed out',{cause:last});
}
async function listen(server){await new Promise((resolve,reject)=>{server.once('error',reject);server.listen(0,'127.0.0.1',resolve);});return server.address().port;}
async function close(server){if(server.listening)await new Promise(r=>server.close(r));}
test('real Rust server, MP3 playback, range, reconnect and lifecycle',{timeout:90000},async()=>{
 const dir=await fs.mkdtemp(path.join(os.tmpdir(),'lol-engine-test-'));
 const repo=process.cwd(),music=path.join(dir,'music'),cfg=path.join(dir,'game.cfg');
 let browser,child,api,probe;
 let game={in_game:true,session_id:1,game_end_event_seen:false,reconnect_pending:false,game_time:10};
 let available=true,childError;
 try{
  await fs.mkdir(music);
  // Pinned pure JS encoder; no reliance on runner FFmpeg or external fixture files.
  const sandbox={};vm.createContext(sandbox);
  vm.runInContext(fsSync.readFileSync(require.resolve('lamejs/lame.min.js'),'utf8'),sandbox);
  const encoder=new sandbox.lamejs.Mp3Encoder(1,44100,64),chunks=[];
  for(let offset=0;offset<44100*30;offset+=1152){
   const samples=new Int16Array(Math.min(1152,44100*30-offset));
   for(let i=0;i<samples.length;i++)samples[i]=Math.round(3000*Math.sin(2*Math.PI*440*(offset+i)/44100));
   const encoded=encoder.encodeBuffer(samples);if(encoded.length)chunks.push(Buffer.from(encoded));
  }
  chunks.push(Buffer.from(encoder.flush()));const mp3=Buffer.concat(chunks);
  for(const name of ['test one.mp3','test two.MP3'])await fs.writeFile(path.join(music,name),mp3);
  await fs.writeFile(cfg,'MusicVolume=0.6\n');
  api=http.createServer((req,res)=>{
   if(req.url!='/api/status'||!available){res.statusCode=503;res.end();return;}
   res.setHeader('Content-Type','application/json');
   res.end(JSON.stringify({manager:{instance_id:'integration-test'},lol:game}));
  });
  const apiPort=await listen(api);
  probe=http.createServer();const port=await listen(probe);await close(probe);
  const conf=path.join(dir,'config.json');
  await fs.writeFile(conf,JSON.stringify({paths:{sound_player_html:path.join(repo,'web','Sound_Player.html'),sound_manager_html:path.join(repo,'web','Sound_Manager.html'),bgm_default:'music',lol_game_cfg:'game.cfg',shuffle_state:'state.json',event_root:'music'},event_sounds:{TEST_MAIN:{file:'test one.mp3',volume:0.8},TEST_EXCEPTION:{file:'test two.MP3',volume:0.5}},server:{port,api_manager_port:apiPort},background:{volume_scale:'fraction',fade_in_ms:150,fade_out_ms:150,duck_in_ms:100,duck_out_ms:100}}));
  const exe=process.env.ENGINE_EXE||path.join(repo,'target','x86_64-pc-windows-msvc','release','LOL_Sound_Engine.exe');
  child=spawn(exe,['--config',conf],{stdio:'inherit'});child.on('error',e=>childError=e);
  const base='http://127.0.0.1:'+port;
  async function status(){if(childError)throw childError;const r=await fetch(base+'/api/background-preview',{signal:AbortSignal.timeout(2000)});assert.equal(r.status,200);return r.json();}
  const first=await eventually(async()=>{const s=await status();return s.active&&s.track_id&&s.gain===0.6?s:null;});
  const range=await fetch(base+'/background-audio/'+first.track_id,{headers:{Range:'bytes=0-99'}});
  assert.equal(range.status,206);assert.equal((await range.arrayBuffer()).byteLength,100);
  assert.equal((await fetch(base+'/background-audio/not-a-track')).status,404);
  const badHost=await new Promise((resolve,reject)=>{http.get(base+'/api/health',{headers:{Host:'untrusted.example'}},r=>{r.resume();resolve(r.statusCode);}).on('error',reject);});
  assert.equal(badHost,403);
  browser=await chromium.launch({args:['--autoplay-policy=no-user-gesture-required']});
  const page=await browser.newPage();await page.goto(base+'/player');
  await page.waitForFunction(()=>audio.currentTime>0.4&&!audio.paused&&Math.abs(currentLevel()-0.6)<0.02);
  await fs.writeFile(cfg,'MusicVolume=0.35\n');
  await page.waitForFunction(()=>Math.abs(currentLevel()-0.35)<0.02);
  assert.equal(await fs.readFile(cfg,'utf8'),'MusicVolume=0.35\n');
  async function event(action,channel,name){
   return page.evaluate(async body=>{const r=await fetch('/api/preview/events',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(body)});if(!r.ok)throw Error(r.status);return r.json();},{action,channel,...(name?{name}:{})});
  }
  const m=await event('play','main','TEST_MAIN');
  await page.waitForFunction(id=>eventPlayers.get(id)?.audio.currentTime>0.2,m.playback_id);
  await page.waitForFunction(()=>Math.abs(currentLevel()-0.07)<0.02);
  const e=await event('play','exception','TEST_EXCEPTION');
  await page.waitForFunction(id=>eventPlayers.get(id)?.audio.currentTime>0.2,e.playback_id);
  await page.waitForFunction(id=>Math.abs(eventPlayers.get(id).audio.volume-0.56)<0.02,m.playback_id);
  await fs.writeFile(cfg,'MusicVolume=0.5\n');
  await page.waitForFunction(()=>Math.abs(currentLevel()-0.10)<0.02);
  await event('stop','exception');
  await page.waitForFunction(id=>Math.abs(eventPlayers.get(id).audio.volume-0.8)<0.02,m.playback_id);
  assert.ok(Math.abs(await page.evaluate(()=>currentLevel())-0.10)<0.02);
  await event('stop','main');
  await page.waitForFunction(()=>eventPlayers.size===0&&Math.abs(currentLevel()-0.5)<0.02);
  available=false;
  await eventually(async()=>!(await status()).api_connected);
  assert.equal((await status()).track_id,first.track_id);
  available=true;game={...game,in_game:false,reconnect_pending:true};
  await eventually(async()=>(await status()).api_connected);
  assert.equal((await status()).active,true);
  const before=await page.evaluate(()=>audio.currentTime);
  await page.evaluate(()=>ws.close());
  await page.waitForFunction(t=>ws.readyState===WebSocket.OPEN&&audio.currentTime>t+1.6,before);
  assert.equal(await page.evaluate(()=>track),first.track_id);
  game={...game,in_game:true,reconnect_pending:false};
  await page.evaluate(()=>{const event=JSON.stringify({action:'ended',epoch,track_id:track});ws.send(event);ws.send(event);});
  const second=await eventually(async()=>{const s=await status();return s.track_id&&s.track_id!==first.track_id?s:null;});
  assert.notEqual(second.track_name,first.track_name);
  await page.waitForFunction(id=>track===id&&!audio.paused&&audio.currentTime>0.2,second.track_id);
  assert.equal((await status()).track_id,second.track_id);
  assert.equal((await fetch(base+'/background-audio/'+first.track_id)).status,404);
  game={...game,game_end_event_seen:true};
  await page.waitForFunction(()=>track===null&&audio.paused);
  assert.equal((await status()).active,false);
 }finally{
  if(browser)await browser.close();
  if(child&&child.pid&&child.exitCode===null){const exited=new Promise(r=>child.once('exit',r));child.kill();await Promise.race([exited,sleep(3000)]);}
  if(api){api.closeAllConnections();await close(api);}
  if(probe)await close(probe);
  await fs.rm(dir,{recursive:true,force:true,maxRetries:5,retryDelay:200});
 }
});

test('V3 manual mode still follows custom game lifecycle for full-game BGM',{timeout:45000},async()=>{
 const dir=await fs.mkdtemp(path.join(os.tmpdir(),'lol-bgm-v3-'));
 const repo=process.cwd(),music=path.join(dir,'music'),conf=path.join(dir,'config.json');
 let child,api,probe,childError;
 let game={in_game:false,session_id:1,game_end_event_seen:false,reconnect_pending:false,game_time:null};
 try{
  await fs.mkdir(music);await fs.writeFile(path.join(music,'one.mp3'),'fixture: no decoder connected');await fs.writeFile(path.join(music,'two.MP3'),'fixture: no decoder connected');
  await fs.writeFile(path.join(dir,'game.cfg'),'MusicVolume=0.6\n');
  await fs.writeFile(path.join(dir,'Events.jsonc'),JSON.stringify({rule_schema:{version:3},events:{}}));
  api=http.createServer((req,res)=>{
   res.setHeader('Content-Type','application/json');
   if(req.url==='/api/status')res.end(JSON.stringify({manager:{instance_id:'bgm-test'},lol:game}));
   else if(req.url==='/api/cache/allgamedata')res.end(JSON.stringify({session_id:game.session_id,cache:{ok:true,age_ms:0,data:{gameData:{gameTime:game.game_time},events:{Events:[{EventName:'GameStart',EventID:0,EventTime:0}]},allPlayers:[]}}}));
   else{res.statusCode=404;res.end();}
  });
  const apiPort=await listen(api);probe=http.createServer();const port=await listen(probe);await close(probe);
  await fs.writeFile(conf,JSON.stringify({paths:{sound_player_html:path.join(repo,'web','Sound_Player.html'),sound_manager_html:path.join(repo,'web','Sound_Manager.html'),bgm_default:'music',lol_game_cfg:'game.cfg',shuffle_state:'state.json',event_root:'music',events_file:'Events.jsonc'},source:{mode:'custom',fallback_official:false},output:{obs:true,native:false},server:{port,api_manager_port:apiPort},background:{volume_scale:'fraction',fade_in_ms:150,fade_out_ms:150,duck_in_ms:100,duck_out_ms:100}}));
  const exe=process.env.ENGINE_EXE||path.join(repo,'target','x86_64-pc-windows-msvc','release','LOL_Sound_Engine.exe');child=spawn(exe,['--config',conf,'--manual-v3'],{stdio:'inherit'});child.on('error',e=>childError=e);
  const base='http://127.0.0.1:'+port;
  async function get(p){if(childError)throw childError;const r=await fetch(base+p,{signal:AbortSignal.timeout(2000)});assert.equal(r.status,200);return r.json();}
  const status=()=>get('/api/background-preview');
  await eventually(async()=>{const s=await status();return s.api_connected&&!s.active;});
  assert.equal((await get('/api/health')).automatic_rules,false);
  const post=(channel,action)=>fetch(base+'/api/transport',{method:'POST',headers:{Origin:base,'Content-Type':'application/json'},body:JSON.stringify({channel,action})});
  assert.equal((await post('background','next')).status,409);
  game={...game,in_game:true,game_time:5};
  const first=await eventually(async()=>{const s=await status();return s.active&&s.track_id?s:null;});
  assert.equal(first.category,'full_game');assert.equal(first.gain,0.6);assert.equal(first.event_decks.length,0);
  assert.equal((await post('background','next')).status,200);
  const second=await status();assert.notEqual(second.track_name,first.track_name);
  assert.equal((await post('background','next')).status,200);assert.equal((await status()).track_name,first.track_name);
  game={...game,in_game:false,reconnect_pending:true};await sleep(1200);assert.equal((await status()).active,true);
  game={...game,reconnect_pending:false,game_end_event_seen:true};await eventually(async()=>{const s=await status();return !s.active&&s.gain===0;});
  assert.equal((await post('background','next')).status,409);
  game={in_game:true,session_id:2,game_end_event_seen:false,reconnect_pending:false,game_time:3};
  await eventually(async()=>{const s=await status();return s.active&&s.track_id!==second.track_id;});
  assert.equal((await status()).event_decks.length,0);
 }finally{
  if(child&&child.pid&&child.exitCode===null){const exited=new Promise(r=>child.once('exit',r));child.kill();await Promise.race([exited,sleep(3000)]);}
  if(api){api.closeAllConnections();await close(api);}if(probe)await close(probe);
  await fs.rm(dir,{recursive:true,force:true,maxRetries:5,retryDelay:200});
 }
});

test('V3 live ChampionKill reaches real mixer and ducks BGM without /player or economy',{timeout:45000},async()=>{
 const dir=await fs.mkdtemp(path.join(os.tmpdir(),'lol-v3-live-'));const repo=process.cwd(),music=path.join(dir,'music'),sounds=path.join(dir,'sounds'),conf=path.join(dir,'config.json');
 let child,api,probe,childError;let records=[];let game={in_game:false,session_id:1,game_end_event_seen:false,reconnect_pending:false,game_time:null};
 try{
  await fs.mkdir(music);await fs.mkdir(sounds);await fs.writeFile(path.join(music,'bgm.mp3'),'fixture, no output client connected');await fs.writeFile(path.join(sounds,'solo.mp3'),'fixture, no output client connected');await fs.writeFile(path.join(dir,'game.cfg'),'MusicVolume=0.6\n');
  const eq=(v,x)=>({op:'eq',args:[{var:v},x]});
  const rule={rule_schema:{version:3},champion_gender:[{Id:'Aatrox',Name_EN:'Aatrox',Gender:'Male'}],parameters:{kill:{SOUND_PRIORITY:{SOLO_KILL:1}},sound:{SOUNDS:{SOLO_KILL:{file:'solo.mp3',volume:100}}}},audio_pools:{SOLO:{selection:'fixed',sound_keys:['SOLO_KILL']}},events:{SOLO_KILL:{enabled:true,channel:'main',display_name:'Solo kill',priority:{ref:'parameters.kill.SOUND_PRIORITY.SOLO_KILL'},audio:{select:'by_confirmed_self_champion',female:{ref:'audio_pools.SOLO'},non_female:{ref:'audio_pools.SOLO'}}}},state_rules:{initial:{}},dispatch_rules:{ChampionKill:{ordered:[{if:{op:'and',args:[eq('event.actor_relation','self'),{op:'eq',args:[{op:'len',args:[{var:'event.assisters'}]},0]}]},then:[{action:'request_event',event:'SOLO_KILL'}]}]}},priority_rules:{admission_order:[{when:{op:'not',args:[{var:'main.active'}]},result:'play'}]}};
  await fs.writeFile(path.join(dir,'Events.jsonc'),JSON.stringify(rule));
  api=http.createServer((req,res)=>{
   res.setHeader('Content-Type','application/json');const u=new URL(req.url,'http://localhost');
   const data={gameData:{gameTime:game.game_time},activePlayer:{riotId:'Test#1'},allPlayers:[{riotId:'Test#1',rawChampionName:'game_character_displayname_Aatrox',team:'ORDER'}],events:{Events:[{EventName:'GameStart',EventID:0,EventTime:0},...records.map(r=>r.event)]}};
   if(u.pathname==='/api/status')res.end(JSON.stringify({manager:{instance_id:'v3-test'},lol:game}));
   else if(u.pathname==='/api/cache/allgamedata')res.end(JSON.stringify({session_id:game.session_id,cache:{ok:true,age_ms:0,data}}));
   else if(u.pathname==='/api/events')res.end(JSON.stringify({ok:true,manager_instance_id:'v3-test',session_id:game.session_id,session_changed:false,overflowed:false,newest_available_seq:records.length,events:records.filter(r=>r.seq>Number(u.searchParams.get('after_seq')||0))}));
   else{res.statusCode=503;res.end('{}');}
  });
  const apiPort=await listen(api);probe=http.createServer();const port=await listen(probe);await close(probe);
  await fs.writeFile(conf,JSON.stringify({paths:{sound_player_html:path.join(repo,'web','Sound_Player.html'),sound_manager_html:path.join(repo,'web','Sound_Manager.html'),bgm_default:'music',lol_game_cfg:'game.cfg',shuffle_state:'state.json',event_root:'sounds',events_file:'Events.jsonc'},source:{mode:'custom',fallback_official:false},output:{obs:true,native:false},server:{port,api_manager_port:apiPort},background:{volume_scale:'fraction',fade_in_ms:150,fade_out_ms:150,duck_in_ms:100,duck_out_ms:100}}));
  const exe=process.env.ENGINE_EXE||path.join(repo,'target','x86_64-pc-windows-msvc','release','LOL_Sound_Engine.exe');child=spawn(exe,['--config',conf,'--v3-live'],{stdio:'inherit'});child.on('error',e=>childError=e);
  const base='http://127.0.0.1:'+port;async function get(p){if(childError)throw childError;const r=await fetch(base+p,{signal:AbortSignal.timeout(2000)});assert.equal(r.status,200);return r.json();}
  const status=()=>get('/api/background-preview');
  await eventually(async()=>{const s=await status();return s.api_connected&&!s.active;});
  assert.equal((await get('/api/health')).automatic_rules,true);assert.equal((await get('/api/health')).manual_v3,false);
  game={...game,in_game:true,game_time:10};await eventually(async()=>{const s=await status();return s.active&&s.track_id&&s.gain===0.6;});
  await eventually(async()=>{const s=await fs.readFile(path.join(dir,'engine.log'),'utf8');return s.includes('MATCH_START')&&s.includes('EVENTS_READY_ECONOMY_UNAVAILABLE');});
  game={...game,game_time:11};records=[{seq:1,session_id:1,historical:false,event:{EventName:'ChampionKill',EventID:1,EventTime:11,KillerName:'Test#1',Assisters:[]}}];
  const played=await eventually(async()=>{const s=await status();return s.event_decks.some(d=>d.name==='SOLO_KILL')&&Math.abs(s.gain-0.12)<0.001?s:null;});
  assert.equal(played.event_decks.length,1);await sleep(1200);assert.equal((await status()).event_decks[0].id,played.event_decks[0].id);
  const log=await fs.readFile(path.join(dir,'engine.log'),'utf8');assert.ok(log.includes('PLAY_ACCEPTED'));assert.ok(!log.includes('Test#1'));
  game={...game,game_end_event_seen:true};await eventually(async()=>{const s=await status();return !s.active&&s.gain===0&&s.event_decks.length===0;});
 }finally{
  if(child&&child.pid&&child.exitCode===null){const exited=new Promise(r=>child.once('exit',r));child.kill();await Promise.race([exited,sleep(3000)]);}
  if(api){api.closeAllConnections();await close(api);}if(probe)await close(probe);await fs.rm(dir,{recursive:true,force:true,maxRetries:5,retryDelay:200});
 }
});
