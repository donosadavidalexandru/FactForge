//! Runs Claude Code headless (`claude -p`) on this PC. On a Pro/Max plan this
//! draws from the plan's included Agent SDK allowance, not API billing, as long
//! as ANTHROPIC_API_KEY is not set.
use crate::config::{command, Settings};
use crate::plan::{extract_json, Plan};
use anyhow::{anyhow, bail, Context, Result};
use std::io::{Read, Write};
use std::process::Stdio;
use std::time::{Duration, Instant};

pub fn run(settings: &Settings, prompt: &str, allowed_tools: &str, timeout: Duration) -> Result<String> {
    let mut args: Vec<String> = vec!["-p".into(), "--output-format".into(), "json".into()];
    if !allowed_tools.is_empty() {
        args.push("--allowedTools".into());
        args.push(allowed_tools.into());
    }
    if !settings.claude_model.trim().is_empty() {
        args.push("--model".into());
        args.push(settings.claude_model.trim().into());
    }
    let cmd = settings.claude_cmd.trim();
    // npm installs claude as a .cmd shim, which needs cmd.exe on Windows.
    let mut c = if cfg!(windows) && !cmd.to_lowercase().ends_with(".exe") {
        let mut c = command("cmd");
        c.arg("/C").arg(cmd);
        c
    } else {
        command(cmd)
    };
    c.args(&args)
        .env_remove("ANTHROPIC_API_KEY") // make sure the subscription login is used
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = c.spawn().with_context(|| {
        format!("could not start Claude Code (`{cmd}`). Is it installed and on PATH? See Help.")
    })?;
    child.stdin.take().unwrap().write_all(prompt.as_bytes())?;

    let mut out = child.stdout.take().unwrap();
    let mut err = child.stderr.take().unwrap();
    let out_t = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = out.read_to_string(&mut s);
        s
    });
    let err_t = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = err.read_to_string(&mut s);
        s
    });
    let start = Instant::now();
    loop {
        if let Some(_status) = child.try_wait()? {
            break;
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            bail!("Claude Code took longer than {} minutes and was stopped", timeout.as_secs() / 60);
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let stdout = out_t.join().unwrap_or_default();
    let stderr = err_t.join().unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).map_err(|_| {
        anyhow!("unexpected Claude Code output: {}{}", truncate(&stdout, 400), truncate(&stderr, 400))
    })?;
    let result = v.get("result").and_then(|r| r.as_str()).unwrap_or_default().to_string();
    if v.get("is_error").and_then(|e| e.as_bool()).unwrap_or(false) {
        bail!("Claude Code reported an error: {}", truncate(&result, 600));
    }
    Ok(result)
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { s.chars().take(n).collect::<String>() + "…" }
}

pub fn plan_prompt(series: &str, number: u32, topic: Option<&str>, history: &[String]) -> String {
    let topic_line = match topic {
        Some(t) if !t.trim().is_empty() => format!("The fact must be about: {}.", t.trim()),
        _ => "Pick the fact yourself: a surprising, visual fact about a country, a place or geography somewhere in the world.".into(),
    };
    let hist = if history.is_empty() { "(none yet)".to_string() } else { history.join("\n- ") };
    format!(r#"You write one short vertical video (TikTok) for a channel called "{series}" (this is #{number}).
{topic_line}

Do not repeat any of these earlier videos:
- {hist}

Rules:
1. Verify the fact with WebSearch/WebFetch against at least two reliable sources (government, scientific, encyclopedic). If you cannot verify it, pick a different fact. Round numbers the way the sources do and say "about" or "almost" when they do.
2. Script: 45-80 spoken words, 5-8 segments, hook first (the surprising claim), then the evidence, then a one-line payoff. The last segment is exactly: "Follow for a new world fact every day."
3. In "say" write numbers as words ("three thousand four hundred"), in "show" use digits ("3,400 KM"). "show" is the on-screen caption, max 7 words.
4. Each segment has one scene. Scene types (use ISO 3166-1 alpha-2 country codes, e.g. "AU", "JP", "BR"):
   {{"type":"map","country":"JP","label":"JAPAN"}}
   {{"type":"pin","country":"FR","lat":48.86,"lon":2.35,"label":"PARIS"}}
   {{"type":"number","value":3475,"suffix":" km","label":"MOON DIAMETER","approx":false}}
   {{"type":"compare","items":[{{"label":"FRANCE","value":551695,"suffix":" km²"}},{{"label":"TEXAS","value":695662,"suffix":" km²"}}]}}
   {{"type":"overlay","country":"AU","circle_km":3475,"circle_label":"MOON"}}   (true-scale size comparison; or "other_country":"GB" instead of a circle)
   {{"type":"text","text":"SHORT STATEMENT"}}
   {{"type":"outro"}}   (use for the last segment)
   {{"type":"keep"}}    (keep the previous visual)
   The first segment should show a map, pin or overlay. Prefer visuals that prove the fact.
5. "title" is the on-screen headline, max 6 words, uppercase-friendly. "caption" is the TikTok description (1-2 sentences, may end with a question to drive comments). 4-6 relevant hashtags without spaces.

Reply with ONLY this JSON, no other text:
{{"title":"...","fact":"one-sentence fact","sources":[{{"name":"...","url":"https://..."}}],"caption":"...","hashtags":["..."],"segments":[{{"say":"...","show":"...","scene":{{...}}}}]}}"#)
}

pub fn make_plan(settings: &Settings, topic: Option<&str>, history: &[String]) -> Result<Plan> {
    let prompt = plan_prompt(&settings.series_name, settings.fact_counter, topic, history);
    let reply = run(settings, &prompt, "WebSearch,WebFetch", Duration::from_secs(15 * 60))?;
    Plan::parse_from_text(&reply).with_context(|| format!("could not read the plan: {}", truncate(&reply, 300)))
}

/// Ask Claude Code to voice each line with the Higgsfield MCP (plan credits).
pub fn higgsfield_voice_urls(settings: &Settings, lines: &[String]) -> Result<Vec<String>> {
    let server = settings.higgsfield_server.trim();
    let list: Vec<String> = lines.iter().enumerate().map(|(i, l)| format!("{i}: {l}")).collect();
    let prompt = format!(r#"Use the Higgsfield MCP tools (server "{server}") to generate speech for each numbered line below.
Settings for every line: model "text2speech_v2", variant "elevenlabs", voice_type "preset", voice_id "{voice}", use_unlim false.
Use generate_audio_batch with one request per line (index = line number), or generate_audio once per line. Do not change the wording.
Then wait for all jobs with jobs_wait until every job is terminal.
Reply with ONLY JSON in this exact form, URLs in line order: {{"urls":["https://...", "..."]}}
If any line failed, reply {{"error":"reason"}}.

Lines:
{lines}"#, voice = settings.higgsfield_voice_id.trim(), lines = list.join("\n"));
    let reply = run(settings, &prompt, &format!("mcp__{server}"), Duration::from_secs(10 * 60))?;
    let json = extract_json(&reply).ok_or_else(|| anyhow!("no JSON in Higgsfield reply: {}", truncate(&reply, 300)))?;
    let v: serde_json::Value = serde_json::from_str(json)?;
    if let Some(e) = v.get("error").and_then(|e| e.as_str()) {
        bail!("Higgsfield voice failed: {e}");
    }
    let urls: Vec<String> = v
        .get("urls")
        .and_then(|u| u.as_array())
        .ok_or_else(|| anyhow!("Higgsfield reply had no urls"))?
        .iter()
        .filter_map(|u| u.as_str().map(String::from))
        .collect();
    if urls.len() != lines.len() {
        bail!("Higgsfield returned {} clips for {} lines", urls.len(), lines.len());
    }
    Ok(urls)
}
