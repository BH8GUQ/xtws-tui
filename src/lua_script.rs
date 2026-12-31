//! External Lua scoring hook for automatic reply.
//!
//! The user script defines `score(candidate, context)` returning a number that is
//! added to the built-in score. The script runs in a separate `lua` process once
//! per receive slot, with a wall-clock timeout, so errors or infinite loops can
//! never stall decoding or transmission.

use crate::auto_reply::{DecodeCandidate, WorkedContext, grid_distance_km};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

const SCRIPT_TIMEOUT: Duration = Duration::from_millis(800);

const WRAPPER_LUA: &str = r#"
local script_path = arg[1]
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
    local ok, value = pcall(score, candidate, context)
    debug.sethook()
    if not ok then
        return nil, tostring(value)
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
        io.write(string.format("%.6f\n", value))
    else
        io.write("ERR " .. tostring(err):gsub("\n", " ") .. "\n")
    end
end
"#;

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
        let wrapper_path =
            std::env::temp_dir().join(format!("xtws_lua_wrapper_{}.lua", std::process::id()));
        fs::write(&wrapper_path, WRAPPER_LUA)
            .map_err(|error| format!("write lua wrapper: {error}"))?;
        let status = Command::new("lua")
            .arg("-v")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|error| format!("lua not found in PATH: {error}"))?;
        if !status.success() {
            return Err("lua interpreter failed to start".into());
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
            let dxcc = crate::dxcc::entity_for_call(&candidate.call).unwrap_or_default();
            let is_new_dxcc = crate::dxcc::entity_for_call(&candidate.call)
                .map(|entity| !worked.dxcc.contains(&entity))
                .unwrap_or(false);
            let flag = |value: bool| if value { "1" } else { "0" };
            lines.push_str(&format!(
                "{}|{}|{:.1}|{}|{}|{}|{}|{}|{}|{}|{}|{}\n",
                candidate.call,
                candidate.grid,
                candidate.snr_db,
                ctx.my_call,
                ctx.my_grid,
                ctx.protocol,
                distance,
                dxcc,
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
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let output = child.wait_with_output();
            let _ = sender.send(output);
        });
        match receiver.recv_timeout(SCRIPT_TIMEOUT) {
            Ok(Ok(output)) => {
                if !output.status.success() {
                    return Err(format!(
                        "lua failed: {}",
                        String::from_utf8_lossy(&output.stderr).trim()
                    ));
                }
                Ok(String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .map(str::to_string)
                    .collect())
            }
            Ok(Err(error)) => Err(format!("lua output: {error}")),
            Err(_) => {
                // Reap the runaway child so a bad script cannot pile up processes.
                let _ = Command::new("pkill")
                    .args(["-9", "-f", &self.wrapper_path.display().to_string()])
                    .status();
                Err("lua script timed out".into())
            }
        }
    }
}

/// Parses one output line from the Lua wrapper.
pub fn parse_line(line: &str) -> Result<f64, String> {
    let trimmed = line.trim();
    if let Some(error) = trimmed.strip_prefix("ERR ") {
        return Err(error.to_string());
    }
    trimmed
        .parse::<f64>()
        .map_err(|_| format!("invalid script output: {trimmed}"))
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
    fn parses_numeric_and_error_lines() {
        assert!((parse_line("12.5").unwrap() - 12.5).abs() < 0.001);
        assert!(parse_line("ERR boom").is_err());
        assert!(parse_line("not-a-number").is_err());
    }

    #[test]
    fn missing_script_is_rejected() {
        assert!(LuaScorer::load("/nonexistent/path/auto_reply.lua").is_err());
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
}
