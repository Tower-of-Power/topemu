// SPDX-License-Identifier: MPL-2.0
fn main() -> std::process::ExitCode {
    let result = (|| {
        let mut args = std::env::args_os().skip(1);
        let path = args
            .next()
            .ok_or_else(|| std::io::Error::other("usage: top-perf RECORDING.topperf.jsonl"))?;
        if args.next().is_some() {
            return Err(std::io::Error::other(
                "usage: top-perf RECORDING.topperf.jsonl",
            ));
        }
        top_runtime::performance::recording::summarize(
            std::fs::File::open(path)?,
            &mut std::io::stdout().lock(),
        )
    })();
    if let Err(error) = result {
        eprintln!("{error}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}
