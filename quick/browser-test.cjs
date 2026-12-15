// Local DOM and data channel stubs. No device, tunnel or external request.
const fs = require('node:fs');
const vm = require('node:vm');
const assert = require('node:assert/strict');
const elements = {};
function el(id) {
  return elements[id] ||= {value:'', hidden:true, textContent:'', classList:{toggle(name,on){this.on=on}},
      replaceChildren(){}, append(){}, click(){this.onclick()}, play:async()=>{}};
}
const ctx=vm.createContext({document:{getElementById:el,querySelector:el,createElement:()=>el('temp'),createTextNode:s=>s,addEventListener(){}},
  history:{replaceState(){}},location:{href:'https://example.invalid/',origin:'https://example.invalid'},
  window:{addEventListener(){},isSecureContext:true},TextEncoder,TextDecoder,URL,URLSearchParams,performance,clearInterval,clearTimeout});
vm.runInContext(fs.readFileSync(__dirname+'/app.js','utf8'),ctx);
const sent=[];
ctx.dc={readyState:'connecting',send:x=>sent.push(x)};
vm.runInContext('friend="Ana";nickname="me";attach(dc)',ctx);
ctx.dc.readyState='open';
const submit=text=>{el('message').value=text;el('form').onsubmit({preventDefault(){}})};
submit('/mute Ana');assert.equal(el('audio').muted,true);
submit('/unmute #02');assert.equal(el('audio').muted,false);
submit('/kick Ana');submit('/help');submit('/users');submit('NK2.example');submit('#ticket=example');
assert.equal(sent.length,0);
submit('hello');assert.deepEqual(JSON.parse(sent[0]),{Text:'hello'});
ctx.dc.onmessage({data:JSON.stringify({RoomName:'Δράκος'})});assert.equal(el('room').textContent,'Δράκος');
ctx.dc.onmessage({data:JSON.stringify({Kick:'18446744073709551615'})});
assert.match(el('status').textContent,/removed/);assert.equal(el('room').textContent,'');
console.log('Guest command and room tests passed');
