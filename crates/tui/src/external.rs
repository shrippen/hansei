use std::env;
use std::fs;
use std::io::{self, Write};
use std::process::Command;

use hansei_service::{Api, Layout, Secrets};

use crate::model::{External, Msg};

const RUNTIME_VAR: &str = "XDG_RUNTIME_DIR";
const FALLBACK: &str = "vi";

/// Opens a proposal in `$VISUAL` or `$EDITOR`; saving makes your own version. The file holds
/// real secrets, so it lies in the private runtime folder and is removed afterwards.
pub fn edit(api: &dyn Api, what: &External, layout: Layout) -> Msg {
    let edited = || -> Result<(), String> {
        let text = |error: io::Error| error.to_string();
        let view = api
            .file(&what.batch, &what.path, layout, Secrets::Revealed)
            .map_err(|error| error.to_string())?;
        let changed = run_editor(&what.path, &view.content).map_err(text)?;
        if changed != view.content {
            api.edit_file(&what.batch, &what.path, &changed)
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    };
    edited().map_or_else(Msg::Failed, |()| Msg::Nothing)
}

fn run_editor(path: &str, content: &str) -> io::Result<String> {
    let given = |name| env::var(name).ok().filter(|value| !value.is_empty());
    let dir = env::var_os(RUNTIME_VAR)
        .filter(|dir| !dir.is_empty())
        .map_or_else(env::temp_dir, Into::into);
    let name = path.rsplit('/').next().unwrap_or_default();
    let mut file = tempfile::Builder::new()
        .prefix("hansei-")
        .suffix(&format!("-{name}"))
        .tempfile_in(dir)?;
    file.write_all(content.as_bytes())?;

    let editor = given("VISUAL").or_else(|| given("EDITOR"));
    // Through the shell: the variable may hold arguments, e.g. "code --wait".
    let status = Command::new("sh")
        .args(["-c", r#"exec $0 "$1""#])
        .arg(editor.as_deref().unwrap_or(FALLBACK))
        .arg(file.path())
        .status()?;
    if !status.success() {
        return Err(io::Error::other(status.to_string()));
    }
    fs::read_to_string(file.path())
}
