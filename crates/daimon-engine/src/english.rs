// SPDX-License-Identifier: Apache-2.0
//! Clean-room Apache-2.0 English vocabulary and heuristic detector for
//! seamless Chinese-English mixed input inside `daimon-engine`.
//!
//! Prevents English words (such as `what`, `hello`, `github`, `cs2`) from being
//! mangled by aggressive QWERTY pinyin typo corrections into nonsense fragments
//! like `wha't`.

/// Curated everyday, developer, system, AI, and gaming English vocabulary.
/// Tuple format: `(lowercase_key, preferred_display_form, relative_priority)`.
const ENGLISH_WORDS: &[(&str, &str, u16)] = &[
    // Common everyday English
    ("a", "a", 60),
    ("about", "about", 95),
    ("above", "above", 70),
    ("accept", "accept", 75),
    ("account", "account", 85),
    ("action", "action", 80),
    ("active", "active", 80),
    ("add", "add", 90),
    ("admin", "admin", 85),
    ("after", "after", 95),
    ("again", "again", 95),
    ("against", "against", 80),
    ("all", "all", 98),
    ("allow", "allow", 85),
    ("almost", "almost", 85),
    ("alone", "alone", 75),
    ("along", "along", 75),
    ("already", "already", 90),
    ("also", "also", 95),
    ("always", "always", 95),
    ("and", "and", 99),
    ("another", "another", 88),
    ("answer", "answer", 85),
    ("any", "any", 92),
    ("anyone", "anyone", 85),
    ("anything", "anything", 88),
    ("app", "app", 95),
    ("apply", "apply", 85),
    ("are", "are", 98),
    ("area", "area", 80),
    ("around", "around", 85),
    ("ask", "ask", 90),
    ("at", "at", 92),
    ("auto", "auto", 92),
    ("away", "away", 85),
    ("awesome", "awesome", 88),
    ("back", "back", 95),
    ("bad", "bad", 90),
    ("because", "because", 95),
    ("become", "become", 80),
    ("been", "been", 92),
    ("before", "before", 92),
    ("begin", "begin", 80),
    ("believe", "believe", 82),
    ("best", "best", 96),
    ("better", "better", 95),
    ("between", "between", 88),
    ("big", "big", 90),
    ("black", "black", 88),
    ("block", "block", 85),
    ("blue", "blue", 85),
    ("book", "book", 85),
    ("boot", "boot", 88),
    ("both", "both", 90),
    ("box", "box", 85),
    ("break", "break", 88),
    ("bring", "bring", 85),
    ("bro", "bro", 92),
    ("browser", "browser", 88),
    ("bug", "bug", 96),
    ("build", "build", 95),
    ("button", "button", 85),
    ("buy", "buy", 88),
    ("by", "by", 92),
    ("bye", "bye", 92),
    ("cache", "cache", 90),
    ("call", "call", 92),
    ("can", "can", 95),
    ("cancel", "cancel", 90),
    ("case", "case", 88),
    ("change", "change", 92),
    ("chat", "chat", 94),
    ("check", "check", 95),
    ("child", "child", 75),
    ("choice", "choice", 80),
    ("choose", "choose", 85),
    ("city", "city", 80),
    ("class", "class", 90),
    ("clean", "clean", 92),
    ("clear", "clear", 92),
    ("click", "click", 92),
    ("client", "client", 90),
    ("close", "close", 92),
    ("cloud", "cloud", 90),
    ("code", "code", 98),
    ("color", "color", 90),
    ("come", "come", 94),
    ("command", "command", 88),
    ("commit", "commit", 92),
    ("common", "common", 82),
    ("company", "company", 82),
    ("config", "config", 95),
    ("connect", "connect", 90),
    ("console", "console", 88),
    ("content", "content", 85),
    ("context", "context", 88),
    ("continue", "continue", 90),
    ("control", "control", 88),
    ("cool", "cool", 95),
    ("copy", "copy", 95),
    ("core", "core", 90),
    ("cost", "cost", 85),
    ("could", "could", 92),
    ("count", "count", 88),
    ("crash", "crash", 88),
    ("create", "create", 92),
    ("current", "current", 88),
    ("cursor", "cursor", 92),
    ("custom", "custom", 90),
    ("cut", "cut", 85),
    ("dark", "dark", 92),
    ("data", "data", 95),
    ("date", "date", 88),
    ("day", "day", 92),
    ("debug", "debug", 95),
    ("default", "default", 92),
    ("delete", "delete", 92),
    ("demo", "demo", 94),
    ("deploy", "deploy", 88),
    ("design", "design", 92),
    ("desktop", "desktop", 88),
    ("dev", "dev", 92),
    ("did", "did", 90),
    ("diff", "diff", 88),
    ("direct", "direct", 85),
    ("disk", "disk", 88),
    ("display", "display", 85),
    ("do", "do", 95),
    ("doc", "doc", 88),
    ("docs", "docs", 90),
    ("done", "done", 95),
    ("down", "down", 92),
    ("download", "download", 92),
    ("draw", "draw", 85),
    ("drive", "drive", 88),
    ("drop", "drop", 88),
    ("each", "each", 85),
    ("easy", "easy", 95),
    ("edit", "edit", 92),
    ("else", "else", 92),
    ("email", "email", 94),
    ("empty", "empty", 88),
    ("enable", "enable", 88),
    ("end", "end", 92),
    ("engine", "engine", 92),
    ("english", "English", 94),
    ("enough", "enough", 88),
    ("enter", "enter", 92),
    ("env", "env", 88),
    ("error", "error", 95),
    ("even", "even", 88),
    ("event", "event", 90),
    ("ever", "ever", 88),
    ("every", "every", 92),
    ("example", "example", 88),
    ("exit", "exit", 92),
    ("export", "export", 88),
    ("face", "face", 85),
    ("fact", "fact", 85),
    ("fail", "fail", 90),
    ("false", "false", 92),
    ("family", "family", 82),
    ("fast", "fast", 92),
    ("feel", "feel", 90),
    ("few", "few", 85),
    ("file", "file", 95),
    ("filter", "filter", 88),
    ("final", "final", 88),
    ("find", "find", 95),
    ("fine", "fine", 94),
    ("first", "first", 95),
    ("fix", "fix", 96),
    ("flow", "flow", 88),
    ("focus", "focus", 90),
    ("folder", "folder", 88),
    ("follow", "follow", 90),
    ("font", "font", 92),
    ("for", "for", 98),
    ("form", "form", 88),
    ("format", "format", 88),
    ("found", "found", 90),
    ("frame", "frame", 90),
    ("free", "free", 94),
    ("friend", "friend", 90),
    ("from", "from", 96),
    ("full", "full", 92),
    ("fun", "fun", 92),
    ("function", "function", 90),
    ("game", "game", 96),
    ("get", "get", 96),
    ("give", "give", 92),
    ("global", "global", 88),
    ("go", "go", 95),
    ("good", "good", 98),
    ("great", "great", 95),
    ("green", "green", 88),
    ("group", "group", 88),
    ("guide", "guide", 88),
    ("hack", "hack", 85),
    ("half", "half", 82),
    ("hand", "hand", 82),
    ("happen", "happen", 85),
    ("happy", "happy", 94),
    ("hard", "hard", 90),
    ("has", "has", 95),
    ("have", "have", 98),
    ("head", "head", 85),
    ("hear", "hear", 85),
    ("hello", "hello", 99),
    ("help", "help", 98),
    ("here", "here", 96),
    ("hey", "hey", 94),
    ("hi", "hi", 96),
    ("hide", "hide", 90),
    ("high", "high", 92),
    ("his", "his", 88),
    ("history", "history", 90),
    ("home", "home", 95),
    ("hope", "hope", 92),
    ("host", "host", 90),
    ("hot", "hot", 90),
    ("hour", "hour", 85),
    ("house", "house", 85),
    ("how", "how", 98),
    ("however", "however", 82),
    ("http", "http", 92),
    ("https", "https", 94),
    ("icon", "icon", 90),
    ("idea", "idea", 92),
    ("if", "if", 95),
    ("image", "image", 92),
    ("import", "import", 90),
    ("in", "in", 96),
    ("index", "index", 90),
    ("info", "info", 92),
    ("init", "init", 90),
    ("input", "input", 95),
    ("install", "install", 94),
    ("into", "into", 92),
    ("is", "is", 98),
    ("issue", "issue", 92),
    ("it", "it", 98),
    ("item", "item", 88),
    ("its", "its", 90),
    ("job", "job", 88),
    ("join", "join", 88),
    ("just", "just", 98),
    ("keep", "keep", 92),
    ("key", "key", 96),
    ("kill", "kill", 88),
    ("kind", "kind", 88),
    ("know", "know", 96),
    ("label", "label", 85),
    ("language", "language", 88),
    ("last", "last", 92),
    ("late", "late", 88),
    ("later", "later", 92),
    ("launch", "launch", 88),
    ("layout", "layout", 88),
    ("learn", "learn", 90),
    ("leave", "leave", 88),
    ("left", "left", 92),
    ("less", "less", 88),
    ("let", "let", 95),
    ("level", "level", 90),
    ("life", "life", 90),
    ("light", "light", 92),
    ("like", "like", 98),
    ("limit", "limit", 88),
    ("line", "line", 92),
    ("link", "link", 92),
    ("list", "list", 94),
    ("listen", "listen", 85),
    ("little", "little", 90),
    ("live", "live", 92),
    ("load", "load", 92),
    ("local", "local", 92),
    ("lock", "lock", 90),
    ("log", "log", 94),
    ("login", "login", 94),
    ("long", "long", 92),
    ("look", "look", 95),
    ("loop", "loop", 90),
    ("lose", "lose", 85),
    ("love", "love", 96),
    ("low", "low", 90),
    ("made", "made", 90),
    ("mail", "mail", 92),
    ("main", "main", 95),
    ("make", "make", 96),
    ("many", "many", 92),
    ("map", "map", 92),
    ("match", "match", 92),
    ("max", "max", 92),
    ("may", "may", 88),
    ("maybe", "maybe", 94),
    ("me", "me", 92),
    ("mean", "mean", 90),
    ("memory", "memory", 92),
    ("menu", "menu", 92),
    ("merge", "merge", 90),
    ("message", "message", 92),
    ("meta", "meta", 88),
    ("mid", "mid", 90),
    ("might", "might", 88),
    ("min", "min", 90),
    ("mind", "mind", 88),
    ("mine", "mine", 85),
    ("miss", "miss", 88),
    ("mode", "mode", 95),
    ("model", "model", 95),
    ("money", "money", 90),
    ("more", "more", 95),
    ("morning", "morning", 90),
    ("most", "most", 92),
    ("mouse", "mouse", 90),
    ("move", "move", 92),
    ("much", "much", 94),
    ("music", "music", 92),
    ("must", "must", 90),
    ("my", "my", 96),
    ("name", "name", 95),
    ("near", "near", 85),
    ("need", "need", 96),
    ("net", "net", 88),
    ("network", "network", 90),
    ("never", "never", 95),
    ("new", "new", 98),
    ("news", "news", 88),
    ("next", "next", 96),
    ("nice", "nice", 96),
    ("night", "night", 92),
    ("no", "no", 96),
    ("node", "node", 90),
    ("none", "none", 92),
    ("normal", "normal", 90),
    ("not", "not", 98),
    ("note", "note", 92),
    ("nothing", "nothing", 92),
    ("now", "now", 98),
    ("null", "null", 90),
    ("number", "number", 90),
    ("of", "of", 96),
    ("off", "off", 94),
    ("office", "office", 85),
    ("offline", "offline", 90),
    ("often", "often", 85),
    ("oh", "oh", 92),
    ("ok", "ok", 99),
    ("okay", "okay", 95),
    ("old", "old", 90),
    ("on", "on", 96),
    ("once", "once", 88),
    ("one", "one", 96),
    ("online", "online", 92),
    ("only", "only", 95),
    ("open", "open", 98),
    ("option", "option", 88),
    ("or", "or", 95),
    ("order", "order", 88),
    ("other", "other", 92),
    ("our", "our", 90),
    ("out", "out", 94),
    ("over", "over", 92),
    ("own", "own", 88),
    ("page", "page", 92),
    ("part", "part", 90),
    ("pass", "pass", 92),
    ("password", "password", 92),
    ("paste", "paste", 92),
    ("path", "path", 94),
    ("pay", "pay", 88),
    ("people", "people", 90),
    ("ping", "ping", 95),
    ("pixel", "pixel", 90),
    ("place", "place", 88),
    ("plan", "plan", 92),
    ("play", "play", 96),
    ("player", "player", 90),
    ("please", "please", 95),
    ("plugin", "plugin", 92),
    ("point", "point", 90),
    ("port", "port", 90),
    ("post", "post", 92),
    ("power", "power", 92),
    ("press", "press", 90),
    ("pretty", "pretty", 88),
    ("print", "print", 92),
    ("pro", "pro", 92),
    ("problem", "problem", 92),
    ("process", "process", 90),
    ("profile", "profile", 90),
    ("project", "project", 95),
    ("prompt", "prompt", 94),
    ("proxy", "proxy", 92),
    ("public", "public", 90),
    ("pull", "pull", 92),
    ("push", "push", 94),
    ("put", "put", 90),
    ("query", "query", 90),
    ("question", "question", 90),
    ("quick", "quick", 92),
    ("quit", "quit", 90),
    ("rank", "rank", 90),
    ("read", "read", 94),
    ("ready", "ready", 95),
    ("real", "real", 92),
    ("really", "really", 95),
    ("reason", "reason", 88),
    ("red", "red", 90),
    ("release", "release", 94),
    ("reload", "reload", 92),
    ("remember", "remember", 90),
    ("remove", "remove", 92),
    ("render", "render", 92),
    ("reply", "reply", 88),
    ("repo", "repo", 92),
    ("report", "report", 88),
    ("request", "request", 92),
    ("reset", "reset", 94),
    ("restart", "restart", 92),
    ("result", "result", 92),
    ("retry", "retry", 90),
    ("return", "return", 94),
    ("review", "review", 92),
    ("right", "right", 96),
    ("room", "room", 88),
    ("root", "root", 92),
    ("round", "round", 90),
    ("rule", "rule", 88),
    ("run", "run", 95),
    ("safe", "safe", 92),
    ("same", "same", 94),
    ("save", "save", 96),
    ("say", "say", 94),
    ("scale", "scale", 88),
    ("screen", "screen", 92),
    ("script", "script", 92),
    ("scroll", "scroll", 88),
    ("search", "search", 94),
    ("second", "second", 90),
    ("see", "see", 94),
    ("seem", "seem", 85),
    ("select", "select", 92),
    ("send", "send", 95),
    ("server", "server", 95),
    ("session", "session", 90),
    ("set", "set", 94),
    ("setting", "setting", 90),
    ("settings", "settings", 94),
    ("setup", "setup", 92),
    ("share", "share", 92),
    ("shell", "shell", 90),
    ("shift", "Shift", 92),
    ("should", "should", 92),
    ("show", "show", 94),
    ("side", "side", 88),
    ("sign", "sign", 88),
    ("simple", "simple", 92),
    ("since", "since", 88),
    ("size", "size", 92),
    ("skin", "skin", 92),
    ("sleep", "sleep", 90),
    ("slow", "slow", 90),
    ("small", "small", 90),
    ("smart", "smart", 92),
    ("smooth", "smooth", 92),
    ("so", "so", 94),
    ("some", "some", 94),
    ("someone", "someone", 88),
    ("something", "something", 92),
    ("soon", "soon", 90),
    ("sorry", "sorry", 96),
    ("sound", "sound", 88),
    ("source", "source", 92),
    ("space", "space", 92),
    ("speed", "speed", 90),
    ("start", "start", 96),
    ("state", "state", 92),
    ("status", "status", 92),
    ("stay", "stay", 88),
    ("step", "step", 90),
    ("still", "still", 94),
    ("stop", "stop", 96),
    ("store", "store", 90),
    ("stream", "stream", 90),
    ("string", "string", 90),
    ("style", "style", 92),
    ("such", "such", 88),
    ("support", "support", 92),
    ("sure", "sure", 96),
    ("switch", "switch", 94),
    ("sync", "sync", 94),
    ("system", "system", 94),
    ("tab", "Tab", 92),
    ("table", "table", 90),
    ("tag", "tag", 90),
    ("take", "take", 94),
    ("talk", "talk", 92),
    ("task", "task", 92),
    ("team", "team", 92),
    ("tell", "tell", 92),
    ("temp", "temp", 88),
    ("test", "test", 96),
    ("text", "text", 94),
    ("than", "than", 92),
    ("thank", "thank", 94),
    ("thanks", "thanks", 98),
    ("that", "that", 98),
    ("the", "the", 99),
    ("their", "their", 92),
    ("them", "them", 92),
    ("theme", "theme", 94),
    ("then", "then", 95),
    ("there", "there", 96),
    ("these", "these", 92),
    ("they", "they", 95),
    ("thing", "thing", 92),
    ("think", "think", 96),
    ("this", "this", 98),
    ("those", "those", 90),
    ("though", "though", 88),
    ("thread", "thread", 90),
    ("through", "through", 90),
    ("time", "time", 96),
    ("tip", "tip", 88),
    ("to", "to", 96),
    ("today", "today", 94),
    ("together", "together", 90),
    ("token", "token", 94),
    ("tomorrow", "tomorrow", 90),
    ("too", "too", 95),
    ("tool", "tool", 92),
    ("top", "top", 92),
    ("true", "true", 94),
    ("try", "try", 95),
    ("turn", "turn", 90),
    ("two", "two", 92),
    ("type", "type", 94),
    ("under", "under", 88),
    ("undo", "undo", 90),
    ("until", "until", 88),
    ("up", "up", 94),
    ("update", "update", 95),
    ("upload", "upload", 90),
    ("url", "URL", 92),
    ("us", "us", 90),
    ("use", "use", 96),
    ("used", "used", 90),
    ("user", "user", 94),
    ("using", "using", 92),
    ("value", "value", 90),
    ("version", "version", 92),
    ("very", "very", 96),
    ("video", "video", 94),
    ("view", "view", 92),
    ("wait", "wait", 96),
    ("want", "want", 96),
    ("watch", "watch", 92),
    ("water", "water", 88),
    ("way", "way", 92),
    ("we", "we", 94),
    ("web", "web", 94),
    ("well", "well", 95),
    ("were", "were", 92),
    ("what", "what", 100),
    ("when", "when", 98),
    ("where", "where", 98),
    ("which", "which", 96),
    ("while", "while", 94),
    ("white", "white", 90),
    ("who", "who", 96),
    ("why", "why", 98),
    ("will", "will", 96),
    ("win", "win", 94),
    ("window", "window", 94),
    ("with", "with", 98),
    ("without", "without", 92),
    ("word", "word", 92),
    ("work", "work", 96),
    ("world", "world", 96),
    ("would", "would", 94),
    ("write", "write", 92),
    ("wrong", "wrong", 92),
    ("yeah", "yeah", 96),
    ("year", "year", 92),
    ("yes", "yes", 98),
    ("yet", "yet", 88),
    ("you", "you", 99),
    ("your", "your", 96),
    ("zero", "zero", 90),
    // Tech, Dev, AI & Platforms
    ("ai", "AI", 98),
    ("api", "API", 98),
    ("android", "Android", 92),
    ("apple", "Apple", 92),
    ("arch", "arch", 86),
    ("async", "async", 90),
    ("cargo", "cargo", 92),
    ("chrome", "Chrome", 92),
    ("claude", "Claude", 95),
    ("cli", "CLI", 90),
    ("cpu", "CPU", 94),
    ("css", "CSS", 92),
    ("daimon", "Daimon", 100),
    ("deepseek", "DeepSeek", 98),
    ("discord", "Discord", 92),
    ("dll", "DLL", 90),
    ("docker", "Docker", 92),
    ("doubao", "Doubao", 90),
    ("edge", "Edge", 90),
    ("exe", "exe", 90),
    ("gemini", "Gemini", 98),
    ("git", "git", 96),
    ("github", "GitHub", 99),
    ("glm", "GLM", 94),
    ("google", "Google", 96),
    ("gpt", "GPT", 96),
    ("gpu", "GPU", 94),
    ("gui", "GUI", 90),
    ("html", "HTML", 92),
    ("ide", "IDE", 92),
    ("ime", "IME", 95),
    ("ios", "iOS", 92),
    ("iphone", "iPhone", 92),
    ("ip", "IP", 92),
    ("java", "Java", 92),
    ("js", "JS", 92),
    ("json", "JSON", 95),
    ("kimi", "Kimi", 96),
    ("linux", "Linux", 94),
    ("llm", "LLM", 94),
    ("mac", "Mac", 92),
    ("macos", "macOS", 92),
    ("markdown", "Markdown", 90),
    ("microsoft", "Microsoft", 92),
    ("node", "Node", 90),
    ("npm", "npm", 92),
    ("nvidia", "NVIDIA", 92),
    ("ollama", "Ollama", 96),
    ("openai", "OpenAI", 98),
    ("openrouter", "OpenRouter", 95),
    ("pdf", "PDF", 92),
    ("png", "PNG", 90),
    ("powershell", "PowerShell", 90),
    ("python", "Python", 96),
    ("qwen", "Qwen", 96),
    ("ram", "RAM", 92),
    ("react", "React", 92),
    ("rust", "Rust", 97),
    ("sdk", "SDK", 92),
    ("siliconflow", "SiliconFlow", 94),
    ("sql", "SQL", 92),
    ("ssh", "SSH", 92),
    ("steam", "Steam", 96),
    ("svg", "SVG", 90),
    ("tcp", "TCP", 90),
    ("toml", "TOML", 92),
    ("ts", "TS", 90),
    ("tsf", "TSF", 92),
    ("typescript", "TypeScript", 94),
    ("ui", "UI", 94),
    ("udp", "UDP", 90),
    ("usb", "USB", 90),
    ("utf8", "UTF-8", 90),
    ("vpn", "VPN", 92),
    ("vscode", "VSCode", 96),
    ("vue", "Vue", 90),
    ("wifi", "WiFi", 94),
    ("win10", "Win10", 90),
    ("win11", "Win11", 92),
    ("win32", "Win32", 90),
    ("windows", "Windows", 98),
    ("xml", "XML", 88),
    ("yaml", "YAML", 90),
    ("youtube", "YouTube", 92),
    ("zip", "zip", 90),
    // Gaming terms
    ("afk", "AFK", 94),
    ("aim", "aim", 90),
    ("boss", "boss", 92),
    ("buff", "buff", 92),
    ("cs", "CS", 95),
    ("cs2", "CS2", 99),
    ("csgo", "CSGO", 95),
    ("dps", "DPS", 90),
    ("ez", "ez", 94),
    ("fps", "FPS", 96),
    ("gg", "gg", 98),
    ("glhf", "glhf", 94),
    ("hp", "HP", 92),
    ("lag", "lag", 94),
    ("lol", "lol", 95),
    ("mp", "MP", 90),
    ("nerf", "nerf", 90),
    ("noob", "noob", 90),
    ("npc", "NPC", 94),
    ("nt", "nt", 94),
    ("op", "OP", 92),
    ("pvp", "PvP", 92),
    ("pve", "PvE", 92),
    ("rpg", "RPG", 92),
    ("rush", "rush", 94),
    ("save", "save", 94),
    ("solo", "solo", 92),
    ("tank", "tank", 90),
    ("valorant", "Valorant", 94),
    ("wp", "wp", 96),
    ("wtf", "wtf", 94),
];

/// Returns the exact dictionary entry for `input` (case-insensitive) if present.
pub fn lookup_english_exact(input: &str) -> Option<&'static str> {
    let low = input.trim().to_ascii_lowercase();
    if low.is_empty() {
        return None;
    }
    ENGLISH_WORDS
        .iter()
        .find(|&&(k, _, _)| k == low)
        .map(|&(_, display, _)| display)
}

/// Returns true if `input` matches an exact dictionary English word, ignoring case.
/// Preserves the user's explicit casing if they typed any uppercase letter.
pub fn is_english_exact(input: &str) -> bool {
    lookup_english_exact(input).is_some()
}

/// Looks up exact and prefix-matching English words for mixed input candidates.
/// Exact matches come first, followed by higher-priority shorter completions.
pub fn lookup_english_prefix(input: &str, limit: usize) -> Vec<&'static str> {
    let low = input.trim().to_ascii_lowercase();
    if low.is_empty() || limit == 0 {
        return Vec::new();
    }
    let mut matches: Vec<(&'static str, bool, u16, usize)> = Vec::new();
    for &(key, display, prio) in ENGLISH_WORDS {
        if key == low {
            matches.push((display, true, prio, key.len()));
        } else if low.len() >= 2 && key.starts_with(&low) {
            matches.push((display, false, prio, key.len()));
        }
    }
    matches.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| a.3.cmp(&b.3))
            .then_with(|| a.0.cmp(b.0))
    });
    let mut out = Vec::with_capacity(limit.min(matches.len()));
    for (display, _, _, _) in matches {
        if !out.contains(&display) {
            out.push(display);
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}

/// Heuristic indicating that `input` is likely an English word or identifier
/// rather than a Chinese pinyin typo, so aggressive QWERTY pinyin correction
/// should not rewrite it into fragments like `wha't`.
pub fn looks_like_english(input: &str) -> bool {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return false;
    }
    // Any explicit uppercase letter or digit signals English / identifier intent.
    if trimmed
        .bytes()
        .any(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
    {
        return true;
    }

    let low = trimmed.to_ascii_lowercase();
    if !low.bytes().all(|b| b.is_ascii_lowercase()) {
        return false;
    }

    // Exact match in the clean-room English list only when input is not pure lowercase valid pinyin.
    let valid_pinyin = crate::scheme::is_valid_syllable(&low) || can_segment_as_pinyin(&low);
    if valid_pinyin {
        return false;
    }

    if low.len() >= 3 && lookup_english_exact(&low).is_some() {
        return true;
    }

    // Letter 'v' is not a standard pinyin letter outside valid syllables (lv, nv, lve, nve).
    if low.contains('v') {
        return true;
    }

    // Unambiguously non-pinyin English consonant clusters.
    const ENGLISH_CLUSTERS: &[&str] = &[
        "wh", "th", "ck", "ght", "ph", "qu", "str", "spr", "scr", "thr", "bl", "cl", "fl", "gl",
        "pl", "sl", "br", "cr", "dr", "fr", "gr", "pr", "tr", "wr", "kn", "tw", "sw", "sk", "sm",
        "sn", "sp", "st", "sc", "xt", "ct", "pt", "lk", "rk", "ld", "nd", "rt", "lm", "rn", "mp",
        "nt", "ft", "lt", "zz",
    ];
    if ENGLISH_CLUSTERS.iter().any(|c| low.contains(c)) {
        return true;
    }

    // Prefix of a 3+ char English word when not valid pinyin.
    if low.len() >= 3 {
        if lookup_english_prefix(&low, 1).iter().any(|w| {
            let wl = w.to_ascii_lowercase();
            wl.starts_with(&low) && wl.len() <= low.len() + 6
        }) {
            return true;
        }
    }

    false
}

/// Returns `true` when lowercase ASCII `s` partitions completely into valid pinyin syllables.
fn can_segment_as_pinyin(s: &str) -> bool {
    let n = s.len();
    if n == 0 || !s.bytes().all(|b| b.is_ascii_lowercase()) {
        return false;
    }
    let mut dp = vec![false; n + 1];
    dp[0] = true;
    for i in 0..n {
        if !dp[i] {
            continue;
        }
        let max_len = 6.min(n - i);
        for len in 1..=max_len {
            if crate::scheme::is_valid_syllable(&s[i..i + len]) {
                dp[i + len] = true;
            }
        }
    }
    dp[n]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_common_english_words_and_clusters() {
        assert_eq!(lookup_english_exact("what"), Some("what"));
        assert_eq!(lookup_english_exact("github"), Some("GitHub"));
        assert_eq!(lookup_english_exact("cs2"), Some("CS2"));
        assert!(looks_like_english("what"));
        assert!(looks_like_english("wha"));
        assert!(looks_like_english("hello"));
        assert!(looks_like_english("GitHub"));
        assert!(looks_like_english("cs2"));
        assert!(looks_like_english("vscode"));
    }

    #[test]
    fn does_not_misclassify_normal_pinyin_as_english() {
        assert!(!looks_like_english("nihao"));
        assert!(!looks_like_english("zhongwen"));
        assert!(!looks_like_english("shurufa"));
        assert!(!looks_like_english("zh"));
        assert!(!looks_like_english("ni"));
        assert!(!looks_like_english("hao"));
        // Valid syllables & multi-syllable pinyin that previously triggered v/ENGLISH_CLUSTERS:
        for py in [
            "lv", "nv", "lve", "nve", "qu", "quan", "que", "qun", "you", "gui", "long", "ping",
            "min", "can", "run", "name", "jintian", "wenti", "henduo", "anquan", "diqu",
            "denglu", "wangluo", "pinglun", "quanli",
        ] {
            assert!(!looks_like_english(py), "should not flag pinyin {py} as English");
        }
    }

    #[test]
    fn prefix_lookup_ranks_exact_first() {
        let res = lookup_english_prefix("wha", 5);
        assert_eq!(res.first().copied(), Some("what"));
        let res2 = lookup_english_prefix("what", 5);
        assert_eq!(res2.first().copied(), Some("what"));
    }
}
