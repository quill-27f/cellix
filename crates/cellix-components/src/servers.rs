//! The language servers Settings lists and how each can be installed, as values: what a
//! server covers, how it starts, the ways to install it in the order they're tried, and what
//! Install does on a machine. Finding them and running an install is the app's (`install`).

/// One way to install a server.
#[derive(Clone, Copy, Debug)]
pub enum Way {
    /// `brew install` with these words, where Homebrew is on the PATH.
    Brew(&'static str),
    /// These npm packages, installed for everyone on the machine: into npm's own folder where
    /// the person can write it, and into `~/.local` where they can't, whose `bin` Cellix searches.
    Npm(&'static str),
    /// A tool's own command, run as it's written where its first word is a program here, and
    /// what to call the tool where it isn't.
    Tool(&'static str, &'static str),
    /// A command only a Mac has.
    Mac(&'static str),
    /// The project's own build for this system and processor, fetched into `~/.local/bin`.
    Release(Release),
    /// A package only the system's package manager gives, by its name in each manager.
    System(&'static [(&'static str, &'static str)]),
    /// What has it, where nothing here can install it: words for the row.
    Needs(&'static str),
}

/// A project that publishes its server built for each system, and how the build is packed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Release {
    Marksman,
    RustAnalyzer,
    Taplo,
    Texlab,
    Zls,
    TerraformLs,
}

/// A language server: the languages it covers, how it starts, and the ways to install it,
/// in the order they're tried (see `install`).
pub struct Server {
    pub languages: &'static [&'static str],
    pub command: &'static [&'static str],
    pub ways: &'static [Way],
}

const fn server(
    languages: &'static [&'static str],
    command: &'static [&'static str],
    ways: &'static [Way],
) -> Server {
    Server {
        languages,
        command,
        ways,
    }
}

/// clangd as each Linux's packages name it.
const CLANGD: &[(&str, &str)] = &[
    ("dnf", "clang-tools-extra"),
    ("apt", "clangd"),
    ("pacman", "clang"),
    ("zypper", "clang-tools"),
    ("apk", "clang-extra-tools"),
];

/// The popular servers. A language without one still has colour and word completion.
pub const SERVERS: [Server; 27] = [
    server(
        &["Rust"],
        &["rust-analyzer"],
        &[
            Way::Tool("rustup component add rust-analyzer", "rustup"),
            Way::Brew("rust-analyzer"),
            Way::Release(Release::RustAnalyzer),
        ],
    ),
    server(
        &["Python"],
        &["pyright-langserver", "--stdio"],
        &[Way::Npm("pyright"), Way::Brew("pyright")],
    ),
    server(
        &["TypeScript", "TSX", "JavaScript"],
        &["typescript-language-server", "--stdio"],
        &[
            Way::Npm("typescript typescript-language-server"),
            Way::Brew("typescript-language-server"),
        ],
    ),
    server(
        &["Go"],
        &["gopls"],
        &[
            Way::Tool("go install golang.org/x/tools/gopls@latest", "Go"),
            Way::Brew("gopls"),
        ],
    ),
    server(&["Java"], &["jdtls"], &[Way::Brew("jdtls")]),
    server(
        &["C#"],
        &["csharp-ls"],
        &[Way::Tool(
            "dotnet tool install --global csharp-ls",
            "the .NET SDK",
        )],
    ),
    server(
        &["C", "C++"],
        &["clangd"],
        &[Way::Brew("llvm"), Way::System(CLANGD)],
    ),
    server(
        &["Kotlin"],
        &["kotlin-language-server"],
        &[Way::Brew("kotlin-language-server")],
    ),
    server(
        &["Swift"],
        &["sourcekit-lsp"],
        &[
            Way::Mac("xcode-select --install"),
            Way::Needs("Swift, from swift.org"),
        ],
    ),
    server(
        &["PHP"],
        &["intelephense", "--stdio"],
        &[Way::Npm("intelephense")],
    ),
    server(
        &["Ruby"],
        &["ruby-lsp"],
        &[Way::Tool(
            "gem install --user-install --bindir ~/.local/bin ruby-lsp",
            "Ruby",
        )],
    ),
    server(
        &["Lua"],
        &["lua-language-server"],
        &[Way::Brew("lua-language-server")],
    ),
    server(&["Scala"], &["metals"], &[Way::Brew("metals")]),
    server(&["Elixir"], &["elixir-ls"], &[Way::Brew("elixir-ls")]),
    server(
        &["Haskell"],
        &["haskell-language-server-wrapper", "--lsp"],
        &[Way::Brew("haskell-language-server")],
    ),
    server(
        &["Zig"],
        &["zls"],
        &[Way::Brew("zls"), Way::Release(Release::Zls)],
    ),
    server(
        &["Dart"],
        &["dart", "language-server", "--protocol=lsp"],
        &[Way::Brew("dart"), Way::Needs("the Dart SDK, from dart.dev")],
    ),
    server(
        &["Shell"],
        &["bash-language-server", "start"],
        &[
            Way::Npm("bash-language-server"),
            Way::Brew("bash-language-server"),
        ],
    ),
    server(
        &["Terraform"],
        &["terraform-ls", "serve"],
        &[
            Way::Brew("hashicorp/tap/terraform-ls"),
            Way::Release(Release::TerraformLs),
        ],
    ),
    server(
        &["YAML"],
        &["yaml-language-server", "--stdio"],
        &[
            Way::Npm("yaml-language-server"),
            Way::Brew("yaml-language-server"),
        ],
    ),
    server(
        &["TOML"],
        &["taplo", "lsp", "stdio"],
        &[Way::Brew("taplo"), Way::Release(Release::Taplo)],
    ),
    server(
        &["HTML"],
        &["vscode-html-language-server", "--stdio"],
        &[Way::Npm("vscode-langservers-extracted")],
    ),
    server(
        &["CSS"],
        &["vscode-css-language-server", "--stdio"],
        &[Way::Npm("vscode-langservers-extracted")],
    ),
    server(
        &["JSON"],
        &["vscode-json-language-server", "--stdio"],
        &[Way::Npm("vscode-langservers-extracted")],
    ),
    server(
        &["Dockerfile"],
        &["docker-langserver", "--stdio"],
        &[Way::Npm("dockerfile-language-server-nodejs")],
    ),
    server(
        &["LaTeX"],
        &["texlab"],
        &[Way::Brew("texlab tectonic"), Way::Release(Release::Texlab)],
    ),
    server(
        &["Markdown"],
        &["marksman", "server"],
        &[Way::Brew("marksman"), Way::Release(Release::Marksman)],
    ),
];

/// What a server's Install does on this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    /// A command for `sh`, and how its row says it: "Runs" and the command, or for a build
    /// that's fetched, where from and where to.
    Run { shell: String, says: String },
    /// Nothing here can install it: what's needed, and a command for the person to run, where
    /// one would help.
    Needs { says: String, copy: Option<String> },
}

impl Plan {
    /// The words its row shows while it's pointed at.
    pub fn says(&self) -> &str {
        match self {
            Plan::Run { says, .. } | Plan::Needs { says, .. } => says,
        }
    }

    /// A word or two its row shows at rest: the tool that installs it ("npm", "brew", "go"),
    /// where a build is fetched from ("GitHub"), or what it needs ("needs .NET SDK").
    pub fn tag(&self) -> String {
        let says = self.says();
        if let Some(from) = says.strip_prefix("Fetches ") {
            let (_, after) = from.split_once(" from ").unwrap_or(("", from));
            return after
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .to_string();
        }
        if let Some(command) = says.strip_prefix("Runs ") {
            return command
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .to_string();
        }
        let needs = says.strip_prefix("Needs ").unwrap_or(says);
        let first = needs.split(',').next().unwrap_or(needs).trim();
        format!("needs {}", first.strip_prefix("the ").unwrap_or(first))
    }
}
