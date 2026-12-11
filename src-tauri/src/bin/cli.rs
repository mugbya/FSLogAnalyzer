//! headless 验证模式：fsloganalyzer-cli --analyze <日志路径>

use fsloganalyzer_lib::{analysis::analyze, parser::parse_file};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() > 2 && args[1] == "--analyze" {
        if let Err(e) = headless_analyze(&args[2]) {
            eprintln!("分析失败: {}", e);
            std::process::exit(1);
        }
        return;
    }
    eprintln!("用法: cli --analyze <FS日志路径>");
    std::process::exit(2);
}

fn headless_analyze(path: &str) -> Result<(), String> {
    let out = parse_file(path, None)?;
    let result = analyze(out.events, out.time_start, out.time_end, out.total_lines, out.call_logs);

    println!("==== FS 日志分析结果 ====");
    println!("文件: {}", path);
    println!("总行数: {}", result.total_lines);
    if let (Some(s), Some(e)) = (result.time_start, result.time_end) {
        println!(
            "时间范围: {} ~ {}",
            s.format("%Y-%m-%d %H:%M:%S"),
            e.format("%Y-%m-%d %H:%M:%S")
        );
    }
    println!("通话总数: {}", result.calls.len());
    for mode in ["呼叫中心", "点对点"] {
        let n = result
            .calls
            .iter()
            .filter(|c| c.mode.label() == mode)
            .count();
        println!("  {} 通话: {} 通", mode, n);
    }

    println!("\n---- 队列统计 ----");
    for q in &result.queues {
        println!(
            "队列 {} (被叫: {}): 通话 {} 通, 接通 {}",
            q.name,
            if q.callees.is_empty() { "-".to_string() } else { q.callees.join(",") },
            q.total_calls,
            q.answered_calls
        );
        for seg in &q.membership_timeline {
            println!(
                "    成员段 {} ~ {}: [{}] ({})",
                seg.start.format("%H:%M:%S"),
                seg.end
                    .map(|t| t.format("%H:%M:%S").to_string())
                    .unwrap_or_else(|| "日志结束".into()),
                seg.agents.join(","),
                seg.change
            );
        }
    }

    println!("\n---- 坐席统计 ----");
    for a in &result.agents {
        println!(
            "坐席 {}: 所在队列 [{}], 接听 {} 次",
            a.name,
            a.queues.join(","),
            a.answered_count
        );
    }

    println!("\n---- 设备注册统计 ----");
    for r in &result.registrations {
        println!(
            "设备 {}: 注册 {} 次 (重试 {} 次), 失败 {}, 首次 {}, 最近 {}, expires {:?}, 最小间隔 {}s{}",
            r.user,
            r.total,
            r.retried,
            r.failed,
            r.first.map(|t| t.format("%H:%M:%S").to_string()).unwrap_or_default(),
            r.last.map(|t| t.format("%H:%M:%S").to_string()).unwrap_or_default(),
            r.expires,
            r.min_gap_secs.map(|s| s.to_string()).unwrap_or_else(|| "-".into()),
            if r.min_gap_secs.map(|s| s < 60).unwrap_or(false) { " [频繁刷新]" } else { "" }
        );
    }

    println!("\n---- 抽样通话 ----");
    for c in result.calls.iter().filter(|c| c.attempts.len() > 1).take(3) {
        println!(
            "[{}] {} -> {} (队列 {}, {} 个坐席振铃, 接听: {})",
            c.ts_start.format("%H:%M:%S"),
            c.caller.as_deref().unwrap_or("-"),
            c.callee.as_deref().unwrap_or("-"),
            c.queue.as_deref().unwrap_or("-"),
            c.attempts.len(),
            c.answered_agent.as_deref().unwrap_or("-")
        );
        for at in &c.attempts {
            println!("    {} {} {}", at.ts.format("%H:%M:%S"), at.agent, at.outcome.label());
        }
        println!("    流程:");
        for n in &c.flow {
            println!(
                "      [{}] {} ({})",
                match n.status.as_str() {
                    "ok" => "✓".to_string(),
                    "fail" => "✗".to_string(),
                    "end" => "■".to_string(),
                    _ => "·".to_string(),
                },
                n.title,
                n.desc
            );
            for l in &n.logs {
                println!("        | {}", l);
            }
        }
    }
    Ok(())
}
