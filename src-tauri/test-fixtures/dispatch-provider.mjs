import http from "node:http";
import { realpathSync, writeFileSync } from "node:fs";
import path from "node:path";

// Loopback provider for the opt-in installed-CLI dispatch test. Never reads credentials.
const directory = realpathSync.native(process.argv[2]);
const waiting = new Map();
const server = http.createServer(async (req, res) => {
  try {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    if (req.method !== "POST") { res.writeHead(404).end(); return; }
    const body = JSON.parse(Buffer.concat(chunks));
    if (req.url.includes("count_tokens")) { res.end(JSON.stringify({input_tokens: 10})); return; }
    const anthropic = req.url.includes("messages");
    const history = JSON.stringify(body.messages ?? []);
    const model = body.model;
    const job = ["frontend", "backend", "docs"].find(name => history.includes("JOB_" + name));
    if (req.url.includes("/responses")) {
      // Real Codex process, synthetic Responses API. The backend contract must
      // reach the documentation worker over a worker-to-worker edge.
      let item = {id:"msg_backend",type:"message",role:"assistant",status:"completed",
        content:[{type:"output_text",text:"HANDOFF_API_V2",annotations:[]}]};
      const input=JSON.stringify(body.input??[]);
      const result=(body.input??[]).find(v=>v.type==="function_call_output" && v.call_id==="call_edit");
      if(result && item.content) item.content[0].text=String(result.output).slice(0,1600);
      const attemptEdit=input.includes("LOCAL_WRITE_PROBE") && !input.includes("call_edit");
      if(attemptEdit) {
        item={type:"function_call",id:"fc_edit",call_id:"call_edit",name:"exec_command",
          arguments:JSON.stringify({cmd:"node fixture-write.cjs"})};
      }
      const response = {id:"resp_backend",object:"response",model,status:"completed",output:[item],
        usage:{input_tokens:10,output_tokens:5,total_tokens:15}};
      res.writeHead(200,{"Content-Type":"text/event-stream"});
      const emit=(type,extra)=>res.write("event: "+type+"\ndata: "+JSON.stringify({type,...extra})+"\n\n");
      emit("response.created",{response:{...response,status:"in_progress",output:[]}});
      emit("response.output_item.added",{output_index:0,item:{...item,status:"in_progress",content:[]}});
      if(!attemptEdit)emit("response.output_text.delta",{item_id:item.id,output_index:0,content_index:0,delta:item.content[0].text});
      emit("response.output_item.done",{output_index:0,item});
      emit("response.completed",{response}); res.end();return;
    }
    const team = history.includes("STUDIO_FIXTURE");
    const role = /你是(独立|只读) Reviewer/.test(history) ? "reviewer" : history.includes("你是交付 Worker") ? "worker" : "leader";
    const tools = (body.tools ?? []).map(t => t.function ?? t);
    const writer = tools.find(t => /^(Write|WriteFile)$/i.test(t.name));
    const hasResult = (body.messages ?? []).some(m => m.role === "tool" || (Array.isArray(m.content) && m.content.some(c => c.type === "tool_result")));
    const write = job && role === "worker" && writer && !hasResult;
    // All three workers must reach the server before any of them can write.
    if (write && !team && !waiting.has(job)) {
      await new Promise(resolve => {
        waiting.set(job, resolve);
        if (waiting.size === 3) for (const release of waiting.values()) release();
      });
    }
    const plan = JSON.stringify(["frontend","backend","docs"].map(name=>({node_id:name,task:"JOB_"+name,acceptance:"Deliver "+name})));
    const reply = role === "reviewer" ? "Checked fixture.\nDELIVERY_VERDICT: PASS" : role === "worker" ? "Wrote delivery.txt" : team ? plan : "Create delivery.txt with the assigned model.";
    const args = {file_path: path.join(directory, job ?? "unknown", "delivery.txt"), content: team && job==="docs" ? (history.includes("HANDOFF_API_V2")?"documented-v2":"missing-handoff") : model};
    if (writer && "path" in ((writer.input_schema ?? writer.parameters)?.properties ?? {})) {
      args.path = args.file_path; delete args.file_path;
    }
    const id = "fixture-call";
    res.writeHead(200, {"Content-Type":body.stream ? "text/event-stream" : "application/json"});
    if (anthropic) {
      const block = write ? {type:"tool_use", id, name:writer.name,input:args} : {type:"text",text:reply};
      const reason = write ? "tool_use" : "end_turn";
      const message = {id:"msg_fixture",type:"message",role:"assistant",model,content:[block],stop_reason:reason,stop_sequence:null,usage:{input_tokens:10,output_tokens:5}};
      if (!body.stream) { res.end(JSON.stringify(message)); return; }
      const event = (type, data) => res.write("event: "+type+"\ndata: "+JSON.stringify({type,...data})+"\n\n");
      event("message_start",{message:{...message,content:[],stop_reason:null}});
      event("content_block_start",{index:0,content_block:write?{...block,input:{}}:{type:"text",text:""}});
      event("content_block_delta",{index:0,delta:write?{type:"input_json_delta",partial_json:JSON.stringify(args)}:{type:"text_delta",text:reply}});
      event("content_block_stop",{index:0});
      event("message_delta",{delta:{stop_reason:reason,stop_sequence:null},usage:{output_tokens:5}});
      event("message_stop",{});
    } else {
      const message = write ? {role:"assistant",tool_calls:[{id,type:"function",function:{name:writer.name,arguments:JSON.stringify(args)}}]} : {role:"assistant",content:reply};
      const reason = write ? "tool_calls" : "stop";
      if (!body.stream) { res.end(JSON.stringify({id, model, choices:[{index:0,message,finish_reason:reason}]})); return; }
      if (write) message.tool_calls[0].index = 0;
      const send = (delta,finish_reason) => res.write("data: "+JSON.stringify({id,object:"chat.completion.chunk",model,choices:[{index:0,delta,finish_reason}]})+"\n\n");
      send(message,null); send({},reason); res.write("data: [DONE]\n\n");
    }
    res.end();
  } catch { res.writeHead(400).end(); }
});
server.listen(0,"127.0.0.1",()=>writeFileSync(path.join(directory,"port"),String(server.address().port)));
