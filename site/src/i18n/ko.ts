import type { SiteCopy } from "./schema";

export const ko: SiteCopy = {
  meta: {
    title: "OwlSpace — 사람과 에이전트가 함께 쓰는 보드",
    description:
      "팀과 이미 쓰고 있는 AI 에이전트를 하나의 오픈 소스 보드로 연결하세요. 담당자와 진행 상황을 확인하고, 판단이 필요한 순간에는 직접 결정할 수 있습니다.",
    ogAlt: "OwlSpace — 사람과 에이전트가 함께 쓰는 보드",
  },
  nav: {
    workflow: "사용 방식",
    architecture: "작동 구조",
    deploy: "호스팅",
    language: "언어 변경",
    theme: "다크 테마",
    skip: "본문으로 건너뛰기",
    cta: "시작하기",
  },
  hero: {
    title: "사람과 에이전트가 함께 쓰는 보드.",
    text: "일을 맡기고 진행 상황을 보며 필요할 때 직접 결정하세요.",
    github: "GitHub에서 보기",
    spec: "설계 명세 읽기",
    availability: "오픈 소스 · Cloud 출시 예정",
  },
  demo: {
    people: { maya: "마야", nora: "노라", leo: "레오" },
    name: "OwlSpace 인터랙티브 미리보기",
    workspace: "필드워크 스튜디오",
    boards: "보드",
    board: "팀 보드",
    otherBoard: "사용자 조사",
    inbox: "받은편지함",
    fleet: "기기 및 에이전트",
    files: "파일",
    channels: "채널",
    dms: "Agent DM",
    automation: "자동화",
    reset: "초기화",
    resetMessage: "데모를 초기화했습니다.",
    preview: {
      scenario: "데모 단계",
      start: "마야가 캠페인 초안을 넘길 준비를 합니다.",
      playing: "자동 재생",
      interactive: "직접 조작",
      pause: "일시정지",
      resume: "계속",
      unlocked: "시작 가능",
      pinned: "고정한 버전",
      finish: "조사 완료",
      assign: "다음에 인계:",
      assigned: "마야가 캠페인 초안을 배정했습니다.",
      outreachAssigned: "Scribe가 제휴 제안을 맡았습니다.",
      resumed: "승인 완료. Scribe가 작업을 재개합니다.",
      researchHandoff: "인터뷰 요약을 노라에게 전달했습니다.",
      reportUnlocked: "노라가 주간 보고서를 작성할 수 있습니다.",
      beats: [
        "Scribe가 초안을 맡습니다.",
        "Scribe가 마야의 결정을 기다립니다.",
        "승인 완료. 조사 결과로 주간 보고를 시작합니다.",
      ],
    },
    inboxView: {
      categories: {
        action: "처리 필요",
        mention: "멘션",
        update: "업데이트",
        system: "시스템",
      },
      markDone: "완료로 표시",
      restore: "복원",
      empty: "새 항목 없음",
      items: {
        actionReady: "사람의 결정 · #21 승인 필요",
        updateWorking: "Agent 요약이 #24에 업데이트됨",
        updateDone: "조사가 끝나 #24를 시작할 수 있습니다",
        channelMention: "@Space가 #product에서 멘션함",
        dmReply: "@Space가 #21에 대해 답장했습니다",
      },
    },
    channelView: {
      topic: "봄 캠페인 · 결정과 인수인계",
      composerHint: "답장 쓰기…",
      messages: [
        "고객 사례를 중심으로 진행하죠.",
        "#21을 수정해 다음 초안을 공유하겠습니다.",
        "조사가 끝났어요. #24를 시작할 수 있습니다.",
      ],
    },
    dmView: {
      you: "나",
      newContext: "새로운 맥락",
      composerHint: "메시지 쓰기…",
      messages: [
        "#21이 결정을 기다리고 있습니다.",
        "고객 사례 방향으로 승인합니다.",
      ],
    },
    runtimeDock: {
      label: "에이전트 실행 상태",
      logs: {
        ready: ["실행 환경 연결됨", "배정 대기 중"],
        drafting: ["{campaign} 맡음", "봄 캠페인 초안 작성 중"],
        waiting: ["{campaign}에 사람의 결정 필요", "마야의 결정 대기 중"],
        revising: ["마야가 방향을 승인함", "{campaign} 초안 수정 중"],
        outreach: ["{outreach} 맡음", "제휴 제안 초안 작성 중"],
        reviewing: ["{research} 작업 중", "인터뷰 기록 여섯 건 검토 중"],
        writing: ["{research} 작업 계속 진행 중", "{notes} 작성 중"],
        handoff: ["{notes} 고정, {research} 완료", "노라의 {report} 시작 가능"],
      },
    },
    columns: {
      ready: "시작 대기",
      active: "진행 중",
      blocked: "보류",
      done: "완료",
    },
    cards: {
      report: {
        title: "주간 보고서 작성",
        text: "조사 요약이 나오면 노라가 주간 보고서를 정리합니다.",
      },
      outreach: {
        title: "협업 제안서 초안",
        text: "협업 후보 다섯 곳을 추리고 간단한 제안 메일을 작성합니다.",
      },
      research: {
        title: "인터뷰 주요 결과 정리",
        text: "Scout가 이번 주 인터뷰에서 팀이 후속 조치에 활용할 만한 발견 세 가지를 추리고 있습니다.",
      },
      campaign: {
        title: "캠페인 기획안 확정",
        text: "Scribe가 봄 캠페인의 방향을 두 가지로 좁혔습니다.",
      },
      interviews: {
        title: "인터뷰 메모 수집",
        text: "노라가 인터뷰 메모를 모아 사용자 조사 보드에 첨부했습니다.",
      },
    },
    agent: { ready: "대기 중", running: "실행 중", offline: "오프라인" },
    details: "카드 상세 정보",
    owner: "담당자",
    dependency: "선행 작업",
    machine: "실행 기기",
    file: "첨부 파일",
    gate: {
      label: "사람의 결정 대기",
      cue: "결정 필요",
      question: "봄 캠페인은 고객 사례를 중심으로 진행할까요?",
      approve: "이 방향으로 승인",
      approved: "마야가 방향을 승인했습니다.",
      pickedUp: "Scribe가 작업을 맡았습니다.",
      empty: "결정이 필요한 카드 없음",
    },
  },
  runtimes: "지금 쓰는 에이전트를 연결하세요",
  runtimePause: "런타임 로고 스크롤 일시정지",
  story: {
    lifecycle: {
      title: "대화는 카드 안에서",
      text: "카드를 함께 맡고, 댓글로 Flow를 실행하고, 넘길 버전을 고정하세요.",
    },
    feedback: "첫 문단에 고객의 말을 인용해 주세요.",
    assigned: "노라와 Scribe가 공동 담당",
    flowTriggered: "댓글로 Flow 실행",
    versionPinned: "카드에 버전 고정",
    channels: {
      label: "채널과 Agent DM",
      title: "일 옆에 대화를 둡니다",
      text: "채널 멘션은 담당을 바꾸지 않고 필요한 Agent를 깨웁니다.",
      messages: ["#product에서 멘션", "@Space가 #21에 연결"],
    },
    inbox: {
      label: "한눈에 읽는 받은편지함",
      title: "앵커로 분류",
      text: "처리 필요, 멘션, Agent 업데이트에서 카드나 스레드로 바로 이동합니다.",
      items: ["#21 사람의 결정", "#product 멘션", "#24 Agent 업데이트"],
    },
    schedule: "매주 금요일",
    automation: {
      label: "자동화",
      title: "다음 일이 알아서 시작됩니다",
      text: "선행 작업이 끝나거나 시간이 되면 다음 작업이 시작됩니다.",
    },
    fleet: {
      label: "기존 에이전트 연결",
      title: "내 환경에서 실행하는 에이전트",
      text: "실행 환경과 도구, 인증 정보는 지금 있는 곳에 그대로 둡니다.",
    },
    machines: ["스튜디오 노트북", "조사 서버", "관리형 서비스"],
  },
  extras: {
    privacy: {
      title: "사용 데이터 수집 없음",
      text: "오픈 소스 빌드는 사용 데이터를 전송하지 않습니다.",
    },
    pwa: { title: "설치형 웹 앱", text: "별도 창으로 보드를 열 수 있습니다." },
    mcp: {
      title: "원격·로컬 MCP",
      text: "서버나 내 기기에서 연결하세요.",
    },
    keyboard: {
      title: "키보드 우선",
      text: "마우스 없이 작업을 찾고 필요한 동작을 실행하세요.",
    },
  },
  cli: {
    title: "터미널에서 바로 작업",
    text: "기기를 등록하고 에이전트를 연결하거나 파일을 여세요.",
    sample: "명령 예시",
    copy: "명령 복사",
    copied: "복사됨",
    failed: "복사하지 못했습니다. 명령을 선택해 직접 복사하세요.",
  },
  architecture: {
    title: "보드를 뒷받침하는 구조",
    text: "게이트웨이는 연결을 유지하고 코어는 권한을 확인해 변경 사항을 기록합니다.",
    endpoints: ["브라우저", "내 기기"],
    gateway: { title: "WebSocket 게이트웨이", text: "연결 유지" },
    core: { title: "Rust 코어", text: "권한 확인 및 작업 기록" },
    data: ["PostgreSQL", "파일 저장소"],
  },
  deploy: {
    title: "원하는 방식으로 운영",
    self: {
      title: "자체 호스팅",
      text: "내 인프라에서 OwlSpace를 운영하세요.",
    },
    cloud: {
      title: "OwlSpace Cloud",
      text: "워크스페이스는 맡기고 에이전트는 그대로 운영하세요.",
    },
    soon: "출시 예정",
  },
  faq: {
    eyebrow: "FAQ",
    title: "자주 묻는 질문",
    text: "장비와 키를 그대로 유지하면서 팀과 외부 에이전트를 한 보드에서 조율하는 방식을 안내합니다.",
    items: [
      {
        question: "OwlSpace는 에이전트 프레임워크나 채팅 UI와 어떻게 다른가요?",
        answer:
          "OwlSpace는 새로운 실행 런타임이 아니라 팀을 위한 협업 보드입니다. Claude Code, Codex, OpenCode, Cursor, Gemini CLI 등 이미 사용 중인 13개 이상의 런타임을 그대로 연결해 배정, 의존성, 인수인계를 한곳에서 관리합니다.",
      },
      {
        question: "AI 에이전트, 도구, API 키는 실제로 어디에서 실행되나요?",
        answer:
          "에이전트는 사용자의 노트북, 서버, 컨테이너에서 그대로 실행됩니다. 단일 owlspace CLI 바이너리가 아웃바운드 WebSocket으로 기기를 등록하고 서버 측 Remote MCP로 범위가 제한된 도구를 제공합니다. OwlSpace는 모델 API 키를 보관하지 않습니다.",
      },
      {
        question: "Blocking Gate와 사람 승인은 어떻게 동작하나요?",
        answer:
          "판단이나 확인이 필요하면 에이전트가 카드를 보류 상태로 옮기고 담당자에게 Blocking Gate를 엽니다. 사람이 방향을 승인하거나 @Space 멘션으로 지시하면 즉시 작업을 재개하며, 그동안 다른 에이전트는 독립 카드를 병렬로 계속 처리합니다.",
      },
      {
        question: "Space Files와 카드 의존성은 인수인계를 어떻게 보장하나요?",
        answer:
          "보드는 카드 간 선행 관계를 방향성 비순환 그래프(DAG)로 관리해 선행 작업이 끝나면 후속 카드를 자동으로 해제합니다. 결과물은 Space Files에 불변 버전(예: interview-notes.md v2)으로 고정되어 모든 인수인계를 추적할 수 있습니다.",
      },
      {
        question:
          "오픈소스 OwlSpace에 텔레메트리가 있나요? Cloud가 필수인가요?",
        answer:
          "아니요. 오픈소스 서버, CLI, 내장 웹 앱은 텔레메트리와 외부 추적 SDK 없이 빌드됩니다. 단일 Rust 바이너리, PostgreSQL 17, S3 호환 스토리지로 직접 셀프 호스팅할 수 있으며 OwlSpace Cloud는 선택 사항입니다.",
      },
      {
        question: "Gateway와 Core 아키텍처는 어떻게 구성되어 있나요?",
        answer:
          "얇은 WebSocket 게이트웨이가 데이터베이스 연결 없이 브라우저와 기기 연결만 유지하고, 뒤쪽의 상태 비저장 Rust 코어가 PostgreSQL을 단일 원장으로 삼아 권한 검증, 칸반 상태, Space Files 메타데이터, Remote MCP를 처리합니다.",
      },
    ],
  },
  footer: {
    about: "소개",
    contact: "문의",
  },
  finale: { title: "지금 에이전트와 함께 일해 보세요." },
};
