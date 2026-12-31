// Compiled only into tests. Qwen Code 0.34.0 uses two transports (fetch and
// an internal HTTP client). Point both at a local fixture in the test process.
import { registerHooks } from "node:module";
import { createServer } from "node:http";
import { readFileSync } from "node:fs";
const session = JSON.parse(readFileSync("subscription_credentials.json","utf8"));
if (session.tokens.access_token !== "synthetic-local-session") process.exit(31);
const srv = createServer(async (req, res) => {
  let raw="";
  req.setEncoding("utf8");
  for await (const c of req) raw+=c;
  if (req.url !== "/compatible-mode/v1/chat/completions" ||
      req.headers.authorization !== "Bearer synthetic-local-session") process.exit(32);
  const body=JSON.parse(raw);
  if (body.model !== "qwen3.8-max" || !body.stream ||
      body.tools.length !== 1 || body.tools[0].function.name !== "structured_output") process.exit(33);
  const message=JSON.stringify(body.messages);
  if (["private-name","00:00:01","<i>","currently working in the directory","git: ","synthetic-local-session"].some(x=>message.includes(x))) process.exit(34);
  const text=message.includes("The window")?"Окно":message.includes("Hello")?"Привет":null;
  if (!text) process.exit(35);
  const call={index:0,id:"call_001",type:"function",function:{name:"structured_output",
    arguments:JSON.stringify({items:[{id:1,text}]})}};
  function chunk(delta, reason){
    const result={id:"chatcmpl-fixture",object:"chat.completion.chunk",model:body.model,
      created:1000000,choices:[{index:0,delta,finish_reason:reason}]};
    res.write("data: "+JSON.stringify(result)+"\n\n");
  }
  res.writeHead(200,{"Content-Type":"text/event-stream"});
  chunk({role:"assistant",content:null,tool_calls:[call]},null);
  chunk({},"tool_calls");
  res.end("data: [DONE]\n\n");
});
await new Promise(resolve=>srv.listen(0,"127.0.0.1",resolve));
srv.unref();
const local="http://127.0.0.1:"+srv.address().port+"/compatible-mode/v1";
registerHooks({load(url,ctx,next){
  const out=next(url,ctx);
  if(url.includes("/chunks/")&&out.source){
    const s=out.source.toString(), base="https://api.qwen.ai/compatible-mode/v1";
    if(s.includes(base)) return {...out,source:s.replaceAll(base,local)};
  }
  return out;
}});
globalThis.fetch=async request=>{
  const url=new URL(request.url??request);
  if(url.href===local+"/models")return Response.json({data:[{id:"qwen3.8-max"},{id:"new-family"}]});
  throw Error("No external requests in this test");
};
