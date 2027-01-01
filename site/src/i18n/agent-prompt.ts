import type { Locale } from "./schema";

type PromptLabels = {
  eyebrow: string;
  note: string;
  copy: string;
  copied: string;
  copyFailed: string;
  chatgpt: string;
  claude: string;
  perplexity: string;
};

export const agentPromptLabels = {
  en: {
    eyebrow: "Agent prompt",
    note: "Copy the prompt into Gemini, Gemini CLI, Claude Code, Codex, OpenCode, or any agent.",
    copy: "Copy prompt",
    copied: "Prompt copied.",
    copyFailed:
      "Couldn’t copy the prompt. Select the text and copy it manually.",
    chatgpt: "Ask in ChatGPT",
    claude: "Ask in Claude",
    perplexity: "Ask in Perplexity",
  },
  zh: {
    eyebrow: "AI 提示词",
    note: "可将提示词复制到 Gemini、Gemini CLI、Claude Code、Codex、OpenCode 或其他 Agent。",
    copy: "复制提示词",
    copied: "已复制提示词。",
    copyFailed: "复制失败。请选中提示词并手动复制。",
    chatgpt: "问 ChatGPT",
    claude: "问 Claude",
    perplexity: "问 Perplexity",
  },
  ja: {
    eyebrow: "AIプロンプト",
    note: "プロンプトをコピーして、Gemini、Gemini CLI、Claude Code、Codex、OpenCodeなどで使えます。",
    copy: "プロンプトをコピー",
    copied: "プロンプトをコピーしました。",
    copyFailed:
      "コピーできませんでした。プロンプトを選択して手動でコピーしてください。",
    chatgpt: "ChatGPTで聞く",
    claude: "Claudeで聞く",
    perplexity: "Perplexityで聞く",
  },
  "pt-br": {
    eyebrow: "Prompt para IA",
    note: "Copie o prompt para o Gemini, Gemini CLI, Claude Code, Codex, OpenCode ou outro agente.",
    copy: "Copiar prompt",
    copied: "Prompt copiado.",
    copyFailed:
      "Não foi possível copiar. Selecione o prompt e copie manualmente.",
    chatgpt: "Perguntar no ChatGPT",
    claude: "Perguntar no Claude",
    perplexity: "Perguntar no Perplexity",
  },
  "zh-tw": {
    eyebrow: "AI 提示詞",
    note: "可將提示詞複製到 Gemini、Gemini CLI、Claude Code、Codex、OpenCode 或其他 Agent。",
    copy: "複製提示詞",
    copied: "已複製提示詞。",
    copyFailed: "無法複製。請選取提示詞並手動複製。",
    chatgpt: "問 ChatGPT",
    claude: "問 Claude",
    perplexity: "問 Perplexity",
  },
  ko: {
    eyebrow: "AI 프롬프트",
    note: "프롬프트를 복사해 Gemini, Gemini CLI, Claude Code, Codex, OpenCode 등에서 사용하세요.",
    copy: "프롬프트 복사",
    copied: "프롬프트를 복사했습니다.",
    copyFailed: "복사하지 못했습니다. 프롬프트를 선택해 직접 복사하세요.",
    chatgpt: "ChatGPT에 묻기",
    claude: "Claude에 묻기",
    perplexity: "Perplexity에 묻기",
  },
  es: {
    eyebrow: "Prompt para IA",
    note: "Copia el prompt en Gemini, Gemini CLI, Claude Code, Codex, OpenCode o el agente que uses.",
    copy: "Copiar prompt",
    copied: "Prompt copiado.",
    copyFailed:
      "No se pudo copiar. Selecciona el prompt y cópialo manualmente.",
    chatgpt: "Preguntar en ChatGPT",
    claude: "Preguntar en Claude",
    perplexity: "Preguntar en Perplexity",
  },
  fr: {
    eyebrow: "Prompt IA",
    note: "Copiez le prompt dans Gemini, Gemini CLI, Claude Code, Codex, OpenCode ou l’agent de votre choix.",
    copy: "Copier le prompt",
    copied: "Prompt copié.",
    copyFailed:
      "La copie a échoué. Sélectionnez le prompt pour le copier manuellement.",
    chatgpt: "Demander à ChatGPT",
    claude: "Demander à Claude",
    perplexity: "Demander à Perplexity",
  },
  de: {
    eyebrow: "KI-Prompt",
    note: "Kopiere den Prompt in Gemini, Gemini CLI, Claude Code, Codex, OpenCode oder einen anderen Agent.",
    copy: "Prompt kopieren",
    copied: "Prompt kopiert.",
    copyFailed:
      "Kopieren fehlgeschlagen. Markiere den Prompt und kopiere ihn manuell.",
    chatgpt: "ChatGPT fragen",
    claude: "Claude fragen",
    perplexity: "Perplexity fragen",
  },
  ar: {
    eyebrow: "طلب للذكاء الاصطناعي",
    note: "انسخ الطلب إلى Gemini أو Gemini CLI أو Claude Code أو Codex أو OpenCode أو أي وكيل آخر.",
    copy: "نسخ الطلب",
    copied: "تم نسخ الطلب.",
    copyFailed: "تعذّر النسخ. حدّد نص الطلب وانسخه يدويًا.",
    chatgpt: "اسأل ChatGPT",
    claude: "اسأل Claude",
    perplexity: "اسأل Perplexity",
  },
} satisfies Record<Locale, PromptLabels>;

export const homeAgentPrompts = {
  en: {
    eyebrow: "Ask an AI",
    title: "Ask your AI agent how OwlSpace fits your workflow",
    text: "Read this page and ask how my team works across machines. Map one coding, research, operations, or client handoff to shared Kanban boards, Decision Gates, Space Files, and Remote MCP. Should we use OwlSpace Cloud or self-host?",
  },
  zh: {
    eyebrow: "AI 评估",
    title: "问问 AI Agent，OwlSpace 怎么融入你的工作流",
    text: "阅读此页，先问我的团队如何跨设备工作。从开发、调研、运营或客户交付中选一次交接，说明如何用共享看板、人工决策、Space Files 和远程 MCP。我们该用 OwlSpace Cloud 还是自托管？",
  },
  "zh-tw": {
    eyebrow: "AI 評估",
    title: "問問 AI Agent，OwlSpace 如何配合你的工作流程",
    text: "閱讀此頁，先問我的團隊如何跨裝置協作。以開發、研究、營運或客戶交付為例，規劃一次交接，說明如何用共享看板、人工決策、Space Files 和遠端 MCP。我們該用 OwlSpace Cloud 還是自行架設？",
  },
  ja: {
    eyebrow: "AIで検討",
    title: "OwlSpaceが自分たちの仕事に合うか、AIエージェントに聞く",
    text: "このページを読み、チームの複数マシンでの作業を聞いてください。開発、調査、運用、顧客対応から1つ選び、ボード、人の判断、Space Files、リモートMCPでの引き継ぎを提案してください。OwlSpace Cloudとセルフホストのどちらが適していますか？",
  },
  ko: {
    eyebrow: "AI에게 묻기",
    title: "OwlSpace가 우리 팀에 맞는지 AI 에이전트에게 물어보세요",
    text: "이 페이지를 읽고 팀이 여러 기기에서 어떻게 일하는지 물어보세요. 개발, 조사, 운영, 고객 업무 중 하나를 골라 공유 칸반, 승인, Space Files, 원격 MCP로 인계하는 방법을 제안하세요. OwlSpace Cloud와 셀프 호스팅 중 어느 쪽이 맞을까요?",
  },
  es: {
    eyebrow: "Consultar con IA",
    title: "Pregunta a tu agente de IA cómo encaja OwlSpace en tu trabajo",
    text: "Lee esta página y pregunta cómo trabaja mi equipo en distintos equipos. Diseña un traspaso de desarrollo, investigación, operaciones o clientes con tableros Kanban, aprobaciones, Space Files y MCP remoto. ¿Nos conviene OwlSpace Cloud o el alojamiento propio?",
  },
  "pt-br": {
    eyebrow: "Consultar com IA",
    title:
      "Pergunte ao seu agente de IA como o OwlSpace se encaixa no seu trabalho",
    text: "Leia esta página e pergunte como minha equipe trabalha em várias máquinas. Proponha um repasse de desenvolvimento, pesquisa, operações ou atendimento com quadros Kanban, aprovação humana, Space Files e MCP remoto. Convém usar OwlSpace Cloud ou hospedar por conta própria?",
  },
  fr: {
    eyebrow: "Évaluer avec l’IA",
    title:
      "Demandez à votre agent IA comment intégrer OwlSpace à votre travail",
    text: "Lisez cette page et demandez comment mon équipe travaille sur plusieurs machines. Proposez un relais en développement, recherche, opérations ou suivi client avec un tableau Kanban, des validations, Space Files et MCP distant. OwlSpace Cloud ou auto-hébergement ?",
  },
  de: {
    eyebrow: "Mit KI prüfen",
    title: "Frag deinen KI-Agent, wie OwlSpace zu deinem Arbeitsablauf passt",
    text: "Lies diese Seite und frag, wie mein Team auf mehreren Geräten arbeitet. Plane eine Übergabe für Entwicklung, Recherche, Betrieb oder Kundenarbeit mit Kanban-Boards, Freigaben, Space Files und Remote-MCP. Passt OwlSpace Cloud oder Self-Hosting besser?",
  },
  ar: {
    eyebrow: "اسأل الذكاء الاصطناعي",
    title: "اسأل وكيل الذكاء الاصطناعي كيف يلائم OwlSpace سير عملك",
    text: "اقرأ الصفحة واسأل عن عمل فريقي عبر الأجهزة. اقترح تسليم مهمة برمجة أو بحث أو عمليات أو عمل لعميل باستخدام لوحات كانبان والموافقات وملفات المساحة وMCP عن بُعد. هل الأنسب OwlSpace Cloud أم الاستضافة الذاتية؟",
  },
} satisfies Record<Locale, { eyebrow: string; title: string; text: string }>;
