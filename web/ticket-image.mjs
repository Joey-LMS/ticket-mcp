// Local Chrome capture adapted from ticket-report. No listening port or shared profile.
import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import receipt from './receipt.js';

const chrome = process.env.CHROME_PATH || (
  process.platform === 'darwin' ? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'
  : process.platform === 'win32' ? path.join(process.env.ProgramFiles, 'Google', 'Chrome', 'Application', 'chrome.exe')
  : 'google-chrome'
);
const width = 528, scale = 2;
const source = name => fs.readFileSync(new URL(name, import.meta.url), 'utf8');
const ticket = JSON.parse(fs.readFileSync(0, 'utf8'));
const markup = receipt(ticket, true);
const html = `<!doctype html><html lang="zh-CN"><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
<style>${source('style.css')}
main#paper {padding:22px; width:100%}
#paper .ticket {padding:26px 28px}
#paper h2 {font-size:23px}
#paper .headline {text-align:left; font-size:14px; line-height:1.65}
#paper .task {font-size:15px; font-weight:600}
#paper .note {font:13.5px/1.65 -apple-system,'PingFang SC',sans-serif; letter-spacing:0}
#paper .mark {margin-top:5px}
</style><main id="paper">${markup}</main></html>`;

// A local DevTools pipe avoids an open port, a shared profile and extra dependencies.
// Measure only after font layout. Capture exactly that box in device pixels.
async function screenshot(html, folder) {
  const profile = fs.mkdtempSync(path.join(folder, '.ticket-'));
  const child = spawn(chrome, ['--headless=new', '--disable-gpu', '--hide-scrollbars',
    '--disable-background-networking', '--disable-component-update', '--disable-extensions',
    '--no-first-run', '--no-default-browser-check', '--disable-sync', '--remote-debugging-pipe',
    '--user-data-dir=' + profile, 'about:blank'],
    { stdio:['ignore', 'ignore', 'ignore', 'pipe', 'pipe'] });
  const closed = once(child, 'close').catch(() => {});
  const pending = new Map();
  let seq = 0, buffer = '';
  function fail(error) {
    for (const { reject } of pending.values()) reject(error);
    pending.clear();
  }
  child.on('error', fail);
  child.on('exit', code => fail(new Error('Chrome exited before capture (' + code + ')')));
  const timer = setTimeout(() => { fail(new Error('Ticket rendering timed out')); child.kill('SIGKILL'); }, 15000);
  const [, , , input, output] = child.stdio;
  input.on('error', fail);
  output.setEncoding('utf8').on('data', chunk => {
    buffer += chunk;
    const messages = buffer.split('\0');
    buffer = messages.pop();
    for (const msg of messages) {
      const {id, result, error} = JSON.parse(msg);
      const call = pending.get(id);
      if (!call) continue;
      pending.delete(id);
      if (error) call.reject(new Error(error.message));
      else call.resolve(result);
    }
  });
  function send(method, params = {}, sessionId) {
    return new Promise((resolve,reject) => {
      const id = ++seq;
      pending.set(id,{resolve,reject});
      input.write(JSON.stringify({id,method,params,sessionId}) + '\0');
    });
  }
  try {
    const { targetId } = await send('Target.createTarget',{ url:'about:blank' });
    const { sessionId } = await send('Target.attachToTarget',{targetId,flatten:true});
    const page = (method,params) => send(method,params,sessionId);
    await page('Emulation.setDeviceMetricsOverride',{width,height:800,deviceScaleFactor:scale,mobile:false});
    const { frameTree } = await page('Page.getFrameTree');
    await page('Page.setDocumentContent',{frameId:frameTree.frame.id,html});
    const { result } = await page('Runtime.evaluate',{
      expression:'document.fonts.ready.then(() => Math.ceil(document.querySelector("main").getBoundingClientRect().height))',
      awaitPromise:true,returnByValue:true
    });
    const height = result.value;
    if (!Number.isInteger(height) || height < 1) throw new Error('Could not measure ticket height');
    if (height * scale > 24000) throw new Error('ticket too tall');
    const {data} = await page('Page.captureScreenshot',{
      format:'png',captureBeyondViewport:true,clip:{x:0,y:0,width,height,scale:1}
    });
    const png = Buffer.from(data,'base64');
    if (png.readUInt32BE(16)!==width*scale || png.readUInt32BE(20)!==height*scale)
      throw new Error('Chrome returned a cropped image');
    return png;
  } finally {
    input.end();
    child.kill('SIGTERM');
    await closed;
    clearTimeout(timer);
    fs.rmSync(profile,{recursive:true,force:true,maxRetries:3});
  }
}

process.stdout.write(await screenshot(html, process.cwd()));
