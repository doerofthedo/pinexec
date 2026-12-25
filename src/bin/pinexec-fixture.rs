fn main() -> std::io::Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let directory = std::env::current_dir()?;
    let report = serde_json::json!({ "arguments": arguments, "directory": directory });
    std::fs::write("fixture-output.json", report.to_string())
}
