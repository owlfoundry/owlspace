import type { GuideLocale, GuideSlug } from "./routes";

export const guidePromptTitles = {
  en: "Use this guide with your AI agent",
  zh: "用 AI Agent 跟着这篇指南操作",
  ja: "このガイドをAIエージェントで使う",
  "pt-br": "Use este guia com seu agente de IA",
} satisfies Record<GuideLocale, string>;

export const guidePrompts = {
  en: {
    compare:
      "Ask about my team size, devices, and security constraints. Use this guide to shortlist workspaces, explain when OwlSpace or another option fits, and suggest one handoff to test.",
    "compare/vibe-kanban":
      "Ask about my team size, devices, and security constraints. Compare OwlSpace and Vibe Kanban for my Git review and cross-machine handoffs. Tell me which workflow to test first and why.",
    "compare/conductor":
      "Ask about my team size, devices, and security constraints. Compare OwlSpace, Conductor, and Paradev on where agents run and how my team reviews and hands off changes. Flag anything you can’t verify.",
    "compare/paperclip-and-multica":
      "Ask about my team size, devices, and security constraints. Compare OwlSpace, Paperclip, and Multica for actual work handoffs, approvals, and visibility. Which fits, and what should I test before deciding?",
    "agents/claude-code":
      "Use this guide to connect Claude Code to my OwlSpace workspace and run a small first card. Ask about my OS and project path; distinguish native tool approvals from workspace decisions. Use documented commands.",
    "agents/codex":
      "Use this guide to connect Codex CLI to my OwlSpace workspace. Ask about my machine, login, and checkout. Propose a first card with a safe Git workflow and a clear review step. Use documented commands.",
    "agents/opencode":
      "Use this guide to connect OpenCode to my OwlSpace workspace. Ask about my machine, provider, and project path. Help me verify the connection and create a first card with a concrete output. Use documented commands.",
    "agents/gemini-cli":
      "Use this guide to connect Gemini CLI to my OwlSpace workspace. Ask about my OS, native login, and project path. Plan a first read-only audit card with a file handoff. Use documented commands.",
    "agentic-development-environment":
      "Help me map this architecture to my team’s machines, repos, and agent runtimes. Ask what must stay local, then sketch one handoff and explain what state belongs on each machine versus in the workspace.",
    "remote-mcp":
      "Help me connect my MCP client to https://owlspace.app/api/mcp. Ask which client and workspace I use. Start with the narrowest read-only grant, choose OAuth or a scoped PAT, and verify with one read. Don’t ask for secrets.",
    "claude-code-codex-gemini":
      "Ask about my team, project, and two machines. Design a board for Claude Code, Codex, and Gemini CLI with columns, card dependencies, a human Blocking Gate, and read-only Viewers. Use only documented CLI flags.",
    "runtime-accounts":
      "Ask which runtimes and machines I use and which logins must stay separate. Use this guide to choose native or isolated accounts, verify agent bindings, and keep credentials local. Use documented commands.",
  },
  zh: {
    compare:
      "先问我的团队规模、设备和安全要求。按这份指南筛选工作台，说明何时适合用 OwlSpace 或其他方案，并给出一个可试跑的交接任务。",
    "compare/vibe-kanban":
      "先问我的团队规模、设备和安全要求。比较 OwlSpace 和 Vibe Kanban 如何支持 Git 评审与跨设备接力，并建议我先验证哪种流程。",
    "compare/conductor":
      "先问我的团队规模、设备和安全要求。比较 OwlSpace、Conductor 和 Paradev 的执行位置、评审与交接方式。注明无法核实的差异。",
    "compare/paperclip-and-multica":
      "先问我的团队规模、设备和安全要求。比较 OwlSpace、Paperclip 和 Multica 如何处理任务交接、审批和可见范围，并建议一个试跑任务。",
    "agents/claude-code":
      "先问我的系统和项目路径，再按指南把 Claude Code 接入 OwlSpace，创建首张小任务卡片。区分本地工具权限与工作区人工决策。只用文档中的命令。",
    "agents/codex":
      "先问我的设备、登录方式和 Git 目录，再按指南接入 Codex CLI。给首张卡片设计独立分支和评审步骤。只用文档中的命令。",
    "agents/opencode":
      "先问我的设备、模型供应商和项目路径，再按指南接入 OpenCode。验证连接并创建一张产出明确的卡片。只用文档中的命令。",
    "agents/gemini-cli":
      "先问我的系统、原生登录方式和项目路径，再按指南接入 Gemini CLI。设计一张只读检查卡片，并交接结果文件。只用文档中的命令。",
    "agentic-development-environment":
      "先问我的团队有哪些设备、仓库和 Agent，哪些内容必须留在本地。参照指南设计一次交接，列明设备与工作区各自保存的状态。",
    "remote-mcp":
      "先问我用的 MCP 客户端和工作区。协助连接 https://owlspace.app/api/mcp，按需选 OAuth 或限定范围的 PAT，以最小只读权限验证。不要索要密钥。",
    "claude-code-codex-gemini":
      "先问我的团队、项目和两台设备。设计 Claude Code、Codex、Gemini CLI 的接力看板：列、依赖、人工决策与只读查看者。不要编造 CLI 参数。",
    "runtime-accounts":
      "先问各设备上的运行环境和需要分离的登录账号。按指南选择原生或隔离账号，验证 Agent 绑定，凭据留在本地。只用文档中的命令。",
  },
  ja: {
    compare:
      "チーム規模、端末、セキュリティ要件を先に確認してください。このガイドを基にOwlSpaceと他の候補を比較し、最初に試す引き継ぎを1つ提案してください。",
    "compare/vibe-kanban":
      "チーム規模、端末、セキュリティ要件を先に確認し、Gitレビューと別マシンへの引き継ぎでOwlSpaceとVibe Kanbanを比較してください。",
    "compare/conductor":
      "チーム規模、端末、セキュリティ要件を聞いてください。OwlSpace、Conductor、Paradevを実行場所とレビュー・引き継ぎの方法で比較してください。",
    "compare/paperclip-and-multica":
      "チーム規模、端末、セキュリティ要件を聞いてください。OwlSpace、Paperclip、Multicaの引き継ぎ、承認、閲覧範囲を比べてください。",
    "agents/claude-code":
      "OSとプロジェクトのパスを確認し、このガイドに沿ってClaude Codeを接続し、最初のカードを作ってください。ローカルの許可と作業の承認を分けてください。",
    "agents/codex":
      "マシン、ログイン方法、Gitの作業場所を確認してください。このガイドに沿ってCodex CLIを接続し、ブランチとレビュー手順が明確な最初のカードを提案してください。",
    "agents/opencode":
      "マシン、プロバイダー、プロジェクトのパスを確認してください。このガイドに沿ってOpenCodeを接続し、成果物を指定した最初のカードを提案してください。",
    "agents/gemini-cli":
      "OS、ログイン方法、プロジェクトのパスを確認してください。このガイドに沿ってGemini CLIを接続し、結果をファイルで渡す読み取り専用のカードを提案してください。",
    "agentic-development-environment":
      "マシン、リポジトリ、エージェントを確認し、この構成で試す引き継ぎを1つ提案してください。端末に残すデータとワークスペースで共有する状態を区別してください。",
    "remote-mcp":
      "MCPクライアントと対象ワークスペースを確認し、https://owlspace.app/api/mcp への接続を案内してください。最小の読み取り権限で試し、秘密情報は求めないでください。",
    "claude-code-codex-gemini":
      "チーム、案件、2台のマシンを確認してください。Claude Code、Codex、Gemini CLIの作業をボードの列、依存関係、人の承認、閲覧者で整理してください。CLIのオプションは捏造しないでください。",
    "runtime-accounts":
      "利用するマシンと実行環境、分けたいログインを確認してください。このガイドに沿って標準か分離アカウントを選び、接続を検証してください。認証情報は端末に残します。",
  },
  "pt-br": {
    compare:
      "Pergunte pelo tamanho da equipe, dispositivos e requisitos de segurança. Use o guia para comparar OwlSpace e as alternativas, explicar quando cada opção se encaixa e propor um repasse para testar.",
    "compare/vibe-kanban":
      "Pergunte pelo tamanho da equipe, dispositivos e requisitos de segurança. Compare OwlSpace e Vibe Kanban para revisão no Git e repasses entre máquinas. Sugira um fluxo para testar primeiro.",
    "compare/conductor":
      "Pergunte pelo tamanho da equipe, dispositivos e requisitos de segurança. Compare OwlSpace, Conductor e Paradev pelo local de execução e pelo fluxo de revisão e repasse. Indique o que não puder verificar.",
    "compare/paperclip-and-multica":
      "Pergunte pelo tamanho da equipe, dispositivos e requisitos de segurança. Compare OwlSpace, Paperclip e Multica para repasses, aprovações e visibilidade. Sugira uma tarefa para testar antes de decidir.",
    "agents/claude-code":
      "Pergunte pelo sistema e diretório do projeto. Siga o guia para conectar Claude Code ao OwlSpace e criar um primeiro cartão. Separe permissões locais de decisões no workspace. Use comandos documentados.",
    "agents/codex":
      "Pergunte pela máquina, login e repositório. Siga o guia para conectar Codex CLI ao OwlSpace e propor um primeiro cartão com branch e revisão clara. Use comandos documentados.",
    "agents/opencode":
      "Pergunte pela máquina, provedor e diretório do projeto. Siga o guia para conectar OpenCode ao OwlSpace, verificar a conexão e montar um primeiro cartão com uma entrega concreta. Use comandos documentados.",
    "agents/gemini-cli":
      "Pergunte pelo sistema, login nativo e diretório. Siga o guia para conectar Gemini CLI ao OwlSpace e propor um primeiro cartão de auditoria somente leitura que entregue um arquivo. Use comandos documentados.",
    "agentic-development-environment":
      "Pergunte pelas máquinas, repositórios e agentes da equipe e pelo que precisa ficar local. Use a arquitetura do guia para propor um repasse e separar o estado local daquele compartilhado no workspace.",
    "remote-mcp":
      "Pergunte qual cliente MCP e workspace eu uso. Ajude a conectar a https://owlspace.app/api/mcp, escolher OAuth ou PAT com escopo restrito e verificar com a menor permissão de leitura. Não peça credenciais.",
    "claude-code-codex-gemini":
      "Pergunte pela equipe, projeto e duas máquinas. Monte um quadro para Claude Code, Codex e Gemini CLI com colunas, dependências, aprovação humana e acesso de leitura para visualizadores. Use apenas opções documentadas.",
    "runtime-accounts":
      "Pergunte quais máquinas e ambientes uso e quais logins devem ficar separados. Siga o guia para escolher contas nativas ou isoladas e verificar vínculos sem tirar as credenciais da máquina.",
  },
} satisfies Record<GuideLocale, Record<GuideSlug, string>>;
