//! External Lua scoring hook for automatic reply.
//!
//! The user script defines `score(candidate, context)` returning a number that is
//! added to the built-in score. The script runs in a separate `lua` process once
//! per receive slot, with a wall-clock timeout, so errors or infinite loops can
//! never stall decoding or transmission.

use crate::auto_reply::{DecodeCandidate, WorkedContext, grid_distance_km};
use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SCRIPT_TIMEOUT: Duration = Duration::from_millis(800);

const WRAPPER_LUA: &str = r##"
local function stderr_print(...)
    local parts = {}
    for i = 1, select("#", ...) do
        parts[i] = tostring(select(i, ...))
    end
    io.stderr:write(table.concat(parts, "\t") .. "\n")
end
print = stderr_print

local script_path = arg[1]
local debug_script = os.getenv("XTWS_DEBUG_SCRIPT") == "1"
local chunk, load_err = loadfile(script_path)
if not chunk then
    io.stderr:write(tostring(load_err))
    os.exit(1)
end
local ok, run_err = pcall(chunk)
if not ok then
    io.stderr:write(tostring(run_err))
    os.exit(1)
end
if type(score) ~= "function" then
    io.stderr:write("score(candidate, context) is not defined")
    os.exit(1)
end

local function call_score(candidate, context)
    local ticks = 0
    debug.sethook(function()
        ticks = ticks + 1
        if ticks > 100 then
            error("script instruction budget exceeded")
        end
    end, "", 1000)
    local ok, value
    if debug_script then
        ok, value = xpcall(score, debug.traceback, candidate, context)
    else
        ok, value = pcall(score, candidate, context)
    end
    debug.sethook()
    if not ok then
        local message = tostring(value):gsub("\n", " | ")
        return nil, message
    end
    if type(value) ~= "number" then
        return nil, "score() must return a number"
    end
    return value, nil
end

for line in io.lines() do
    local fields = {}
    local start = 1
    while true do
        local pos = string.find(line, "|", start, true)
        if not pos then
            table.insert(fields, string.sub(line, start))
            break
        end
        table.insert(fields, string.sub(line, start, pos - 1))
        start = pos + 1
    end
    local candidate = { call = fields[1], grid = fields[2], snr = tonumber(fields[3]) }
    local context = {
        my_call = fields[4],
        my_grid = fields[5],
        protocol = fields[6],
        snr = candidate.snr,
        is_new_call = fields[9] == "1",
        is_new_grid = fields[10] == "1",
        is_new_dxcc = fields[11] == "1",
        worked_before = fields[12] == "1",
    }
    if fields[7] ~= "" then context.distance_km = tonumber(fields[7]) end
    if fields[8] ~= "" then context.dxcc = fields[8] end
    local value, err = call_score(candidate, context)
    if value then
        io.write(string.format("OK %.6f\n", value))
    else
        io.write("ERR " .. tostring(err):gsub("\n", " ") .. "\n")
    end
end
"##;

pub struct ScriptContext<'a> {
    pub my_call: &'a str,
    pub my_grid: &'a str,
    pub protocol: &'a str,
}

pub struct LuaScorer {
    script_path: String,
    wrapper_path: PathBuf,
}

impl LuaScorer {
    /// Writes the wrapper and checks that the script file and `lua` binary exist.
    pub fn load(path: &str) -> Result<Self, String> {
        if !std::path::Path::new(path).is_file() {
            return Err(format!("script file not found: {path}"));
        }
        let wrapper_path = unique_wrapper_path();
        fs::write(&wrapper_path, WRAPPER_LUA)
            .map_err(|error| format!("write lua wrapper: {error}"))?;
        if let Err(error) = check_lua() {
            let _ = fs::remove_file(&wrapper_path);
            return Err(error);
        }
        Ok(Self {
            script_path: path.to_string(),
            wrapper_path,
        })
    }

    /// Evaluates every candidate in one Lua process. Errors are returned per candidate.
    pub fn score_batch(
        &self,
        candidates: &[DecodeCandidate],
        worked: &WorkedContext,
        ctx: &ScriptContext,
    ) -> Vec<Result<f64, String>> {
        if candidates.is_empty() {
            return Vec::new();
        }
        let input = self.build_input(candidates, worked, ctx);
        match self.run(&input) {
            Ok(lines) => (0..candidates.len())
                .map(|index| match lines.get(index) {
                    Some(line) => parse_line(line),
                    None => Err("script output missing line".into()),
                })
                .collect(),
            Err(error) => candidates.iter().map(|_| Err(error.clone())).collect(),
        }
    }

    fn build_input(
        &self,
        candidates: &[DecodeCandidate],
        worked: &WorkedContext,
        ctx: &ScriptContext,
    ) -> String {
        let mut lines = String::new();
        for candidate in candidates {
            let distance = grid_distance_km(ctx.my_grid, &candidate.grid)
                .map(|km| format!("{km:.1}"))
                .unwrap_or_default();
            let entity = crate::dxcc::entity_for_call(&candidate.call);
            let is_new_dxcc = entity
                .as_ref()
                .map(|name| !worked.dxcc.contains(name))
                .unwrap_or(false);
            let dxcc = entity.unwrap_or_default();
            let flag = |value: bool| if value { "1" } else { "0" };
            lines.push_str(&format!(
                "{}|{}|{:.1}|{}|{}|{}|{}|{}|{}|{}|{}|{}\n",
                sanitize_field(&candidate.call),
                sanitize_field(&candidate.grid),
                candidate.snr_db,
                sanitize_field(ctx.my_call),
                sanitize_field(ctx.my_grid),
                sanitize_field(ctx.protocol),
                distance,
                sanitize_field(&dxcc),
                flag(!worked.calls.contains(&candidate.call)),
                flag(!candidate.grid.is_empty() && !worked.grids.contains(&candidate.grid)),
                flag(is_new_dxcc),
                flag(worked.calls.contains(&candidate.call)),
            ));
        }
        lines
    }

    fn run(&self, input: &str) -> Result<Vec<String>, String> {
        let mut child = Command::new("lua")
            .arg(&self.wrapper_path)
            .arg(&self.script_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("spawn lua: {error}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(input.as_bytes());
        }
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let out_handle = thread::spawn(move || read_stream(stdout));
        let err_handle = thread::spawn(move || read_stream(stderr));
        let deadline = Instant::now() + SCRIPT_TIMEOUT;
        let mut timed_out = false;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        timed_out = true;
                        break None;
                    }
                    thread::sleep(Duration::from_millis(5));
                }
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("wait lua: {error}"));
                }
            }
        };
        let stdout = out_handle.join().unwrap_or_default();
        let stderr = err_handle.join().unwrap_or_default();
        if timed_out {
            return Err("lua script timed out".into());
        }
        let status = status.expect("status exists unless timed out");
        if !status.success() {
            return Err(format!("lua failed: {}", stderr.trim()));
        }
        Ok(stdout.lines().map(str::to_string).collect())
    }
}

fn check_lua() -> Result<(), String> {
    let status = Command::new("lua")
        .arg("-v")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|error| format!("lua not found in PATH: {error}"))?;
    if !status.success() {
        return Err("lua interpreter failed to start".into());
    }
    Ok(())
}

fn unique_wrapper_path() -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "xtws_lua_wrapper_{}_{}_{}.lua",
        std::process::id(),
        nanos,
        seq
    ))
}

fn sanitize_field(value: &str) -> String {
    value
        .chars()
        .map(|c| match c {
            '|' | '\n' | '\r' => ' ',
            other => other,
        })
        .collect()
}

fn read_stream<R: Read>(stream: Option<R>) -> String {
    let Some(mut stream) = stream else {
        return String::new();
    };
    let mut text = String::new();
    let _ = stream.read_to_string(&mut text);
    text
}

/// Parses one output line from the Lua wrapper.
pub fn parse_line(line: &str) -> Result<f64, String> {
    let trimmed = line.trim();
    if let Some(error) = trimmed.strip_prefix("ERR ") {
        return Err(error.to_string());
    }
    let Some(value) = trimmed.strip_prefix("OK ") else {
        return Err(format!("invalid script output: {trimmed}"));
    };
    let parsed = value
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("invalid script output: {trimmed}"))?;
    if !parsed.is_finite() {
        return Err(format!("non-finite script output: {trimmed}"));
    }
    Ok(parsed)
}

impl Drop for LuaScorer {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.wrapper_path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_prefixed_numeric_and_error_lines() {
        assert!((parse_line("OK 12.5").unwrap() - 12.5).abs() < 0.001);
        assert!((parse_line("OK -3.25\n").unwrap() + 3.25).abs() < 0.001);
        assert!(parse_line("ERR boom").is_err());
        assert!(parse_line("not-a-number").is_err());
        assert!(parse_line("12.5").is_err());
        assert!(parse_line("OK NaN").is_err());
        assert!(parse_line("print noise OK 1").is_err());
    }

    #[test]
    fn missing_script_is_rejected() {
        assert!(LuaScorer::load("/nonexistent/path/auto_reply.lua").is_err());
    }

    #[test]
    fn wrapper_prefixes_output_and_redirects_print() {
        assert!(WRAPPER_LUA.contains("print = stderr_print"));
        assert!(WRAPPER_LUA.contains("OK %.6f"));
    }

    #[test]
    fn wrapper_paths_are_unique() {
        assert_ne!(unique_wrapper_path(), unique_wrapper_path());
    }

    #[test]
    fn input_lines_contain_candidate_and_context() {
        let scorer = LuaScorer {
            script_path: "x.lua".into(),
            wrapper_path: PathBuf::from("/tmp/x"),
        };
        let candidate = DecodeCandidate {
            call: "JA1ABC".into(),
            grid: "OM89".into(),
            snr_db: -3.0,
        };
        let worked = WorkedContext {
            calls: Default::default(),
            grids: Default::default(),
            dxcc: Default::default(),
            my_grid: "OM89".into(),
        };
        let context = ScriptContext {
            my_call: "BH8GUQ",
            my_grid: "OM89",
            protocol: "FT8",
        };
        let input = scorer.build_input(&[candidate], &worked, &context);
        let fields: Vec<&str> = input.trim().split('|').collect();
        assert_eq!(fields.len(), 12);
        assert_eq!(fields[0], "JA1ABC");
        assert_eq!(fields[3], "BH8GUQ");
        assert_eq!(fields[5], "FT8");
        assert_eq!(fields[6], "0.0");
        assert_eq!(fields[8], "1");
    }

    #[test]
    fn input_sanitizes_separators_and_newlines() {
        let scorer = LuaScorer {
            script_path: "x.lua".into(),
            wrapper_path: PathBuf::from("/tmp/x"),
        };
        let candidate = DecodeCandidate {
            call: "JA|1".into(),
            grid: "PM\n95".into(),
            snr_db: 0.0,
        };
        let worked = WorkedContext::default();
        let context = ScriptContext {
            my_call: "BH|8",
            my_grid: "OM\r89",
            protocol: "FT\n8",
        };
        let input = scorer.build_input(&[candidate], &worked, &context);
        assert_eq!(input.lines().count(), 1);
        let fields: Vec<&str> = input.trim().split('|').collect();
        assert_eq!(fields.len(), 12);
        assert_eq!(fields[0], "JA 1");
        assert_eq!(fields[1], "PM 95");
        assert_eq!(fields[3], "BH 8");
        assert_eq!(fields[4], "OM 89");
        assert_eq!(fields[5], "FT 8");
    }
}
