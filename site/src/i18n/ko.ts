import type { SiteCopy } from "./schema";

export const ko: SiteCopy = {
  meta: {
    title: "OwlSpace — 사람과 에이전트가 함께 쓰는 보드",
    description:
      "팀과 평소 쓰는 AI 에이전트가 함께 쓰는 오픈 소스 보드입니다. 일을 맡기고 진행 상황을 확인하며, 필요할 때 직접 결정할 수 있습니다.",
    ogAlt: "OwlSpace — 사람과 에이전트가 함께 쓰는 보드",
  },
  nav: {
    workflow: "사용 방법",
    architecture: "시스템 구조",
    deploy: "호스팅",
    language: "언어 변경",
    theme: "다크 테마",
    skip: "본문으로 건너뛰기",
    cta: "시작하기",
  },
  hero: {
    title: "사람과 에이전트가 함께 쓰는 보드.",
    text: "일을 맡기고 진행 상황을 살펴보세요. 결정이 필요할 때는 직접 방향을 정할 수 있습니다.",
    github: "GitHub에서 보기",
    spec: "설계 명세 읽기",
    availability: "오픈 소스 · 클라우드 출시 예정",
  },
  demo: {
    people: { maya: "마야", nora: "노라", leo: "레오" },
    name: "OwlSpace 체험판",
    workspace: "필드워크 스튜디오",
    boards: "보드",
    board: "팀 보드",
    otherBoard: "사용자 조사",
    inbox: "받은 편지함",
    fleet: "에이전트 및 실행 환경",
    files: "파일",
    channels: "채널",
    dms: "에이전트와의 메시지",
    automation: "자동화",
    reset: "초기화",
    resetMessage: "데모를 초기화했습니다.",
    preview: {
      scenario: "데모 단계",
      start: "마야가 캠페인 초안을 배정할 준비를 합니다.",
      playing: "자동 재생",
      interactive: "직접 조작",
      pause: "일시 정지",
      resume: "계속",
      unlocked: "시작 가능",
      pinned: "고정한 버전",
      finish: "조사 완료",
      assign: "작업 맡기기",
      assigned: "마야가 캠페인 초안을 배정했습니다.",
      outreachAssigned: "Scribe가 제휴 제안을 맡았습니다.",
      resumed: "마야가 승인해 Scribe가 작업을 다시 시작합니다.",
      researchHandoff: "인터뷰 요약을 노라에게 전달했습니다.",
      reportUnlocked: "노라가 주간 보고서를 작성할 수 있습니다.",
      beats: [
        "Scribe가 초안을 맡습니다.",
        "Scribe가 마야의 결정을 기다립니다.",
        "캠페인 방향을 승인했습니다. 조사도 끝나 주간 보고서를 쓸 수 있습니다.",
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
        actionReady: "#21에 결정 필요",
        updateWorking: "#24에 에이전트 요약이 준비됨",
        updateDone: "조사가 끝나 #24를 시작할 수 있습니다",
        channelMention: "@Space가 #product에서 나를 멘션함",
        dmReply: "@Space가 #21에 대해 답장했습니다",
      },
    },
    channelView: {
      topic: "봄 캠페인 · 결정과 인수인계",
      composerHint: "답장 쓰기…",
      messages: [
        "고객 사례를 중심으로 진행하죠.",
        "#21을 수정해 다음 초안을 공유하겠습니다.",
        "조사가 끝났습니다. #24를 시작할 수 있습니다.",
      ],
    },
    dmView: {
      you: "나",
      newContext: "컨텍스트 초기화",
      composerHint: "메시지 쓰기…",
      messages: [
        "#21은 결정 대기 중입니다.",
        "고객 사례를 중심으로 진행해 주세요.",
      ],
    },
    runtimeDock: {
      label: "에이전트 실행 상태",
      logs: {
        ready: ["실행 환경 연결됨", "배정 대기 중"],
        drafting: ["{campaign} 맡음", "봄 캠페인 초안 작성 중"],
        waiting: ["{campaign}에 결정 필요", "마야의 결정 대기 중"],
        revising: ["마야가 방향을 승인함", "{campaign} 초안 수정 중"],
        outreach: ["{outreach} 맡음", "제휴 제안 초안 작성 중"],
        reviewing: ["{research} 작업 중", "인터뷰 기록 여섯 건 검토 중"],
        writing: ["{research} 계속 진행 중", "{notes} 작성 중"],
        handoff: ["{notes} 고정, {research} 완료", "노라가 {report} 시작 가능"],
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
        title: "인터뷰 핵심 결과 정리",
        text: "Scout가 이번 주 인터뷰에서 팀이 다음 단계에 활용할 핵심 내용 세 가지를 추리고 있습니다.",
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
    details: "카드 세부 정보",
    owner: "담당자",
    dependency: "선행 작업",
    machine: "실행 위치",
    file: "첨부 파일",
    gate: {
      label: "결정 대기",
      cue: "결정 필요",
      question: "봄 캠페인은 고객 사례를 중심으로 진행할까요?",
      approve: "이 방향으로 승인",
      approved: "마야가 방향을 승인했습니다.",
      pickedUp: "Scribe가 작업을 맡았습니다.",
      empty: "결정이 필요한 카드 없음",
    },
  },
  runtimes: "지금 쓰는 에이전트를 연결하세요",
  runtimePause: "로고 스크롤 일시 정지",
  story: {
    lifecycle: {
      title: "카드에서 함께 논의하세요",
      text: "카드를 함께 맡고, 댓글로 에이전트에게 일을 요청하고, 넘겨줄 버전을 고정하세요.",
    },
    feedback: "첫 문단에 고객의 말을 인용해 주세요.",
    assigned: "노라와 Scribe가 공동 담당",
    flowTriggered: "댓글로 에이전트에 요청",
    versionPinned: "카드에 버전 고정",
    channels: {
      label: "채널 및 에이전트와의 메시지",
      title: "업무와 대화를 한곳에서",
      text: "채널에서 에이전트를 멘션하면 담당자를 바꾸지 않고도 대화에 참여시킬 수 있습니다.",
      messages: ["#product에서 멘션", "@Space가 #21에 연결"],
    },
    inbox: {
      label: "한눈에 보는 받은 편지함",
      title: "업무별로 모아서 보기",
      text: "처리 요청, 멘션, 에이전트 소식을 열면 관련 카드나 대화로 바로 이동합니다.",
      items: ["#21 결정 대기", "#product 멘션", "#24 에이전트 소식"],
    },
    schedule: "매주 금요일",
    automation: {
      label: "자동화",
      title: "다음 작업이 자동으로 시작됩니다",
      text: "선행 작업이 끝나거나 시간이 되면 다음 작업이 시작됩니다.",
    },
    fleet: {
      label: "지금 쓰는 에이전트 연결",
      title: "내 기기에서도, 클라우드에서도",
      text: "로컬 에이전트는 내 기기에서 실행되며, CLI가 기기에서 WebSocket 연결을 시작합니다. A13N Service, Claude Managed Agents, OpenAI Agents API도 연결할 수 있습니다. 클라우드에서는 서비스 제공업체가 에이전트를 실행하고 OwlSpace는 연결용 API 키를 암호화해 저장합니다.",
    },
    machines: ["스튜디오 노트북", "조사 서버", "클라우드 에이전트 서비스"],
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
    text: "기기 등록, 에이전트 연결, 파일 열기를 한곳에서 할 수 있습니다.",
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
      text: "워크스페이스는 저희가 호스팅합니다. 에이전트가 실행될 곳은 직접 선택하세요.",
    },
    soon: "출시 예정",
  },
  faq: {
    eyebrow: "FAQ",
    title: "자주 묻는 질문",
    text: "로컬과 클라우드의 에이전트가 팀과 함께 일하는 방식을 알아보세요.",
    items: [
      {
        question: "OwlSpace는 에이전트 프레임워크나 채팅 앱과 어떻게 다른가요?",
        answer:
          "OwlSpace는 일을 맡기고 선행 작업을 확인하며 결과를 넘겨줄 수 있는 공유 보드입니다. Claude Code, Codex, OpenCode 등 20가지가 넘는 로컬 실행 환경과 클라우드 에이전트 서비스를 연결할 수 있습니다.",
      },
      {
        question: "에이전트는 어디서 실행되고 API 키는 어디에 저장되나요?",
        answer:
          "로컬 에이전트는 내 노트북, 서버 또는 컨테이너에서 실행되며 그곳에 설정한 도구와 인증 정보를 사용합니다. owlspace CLI가 기기에서 WebSocket 연결을 시작합니다. A13N Service, Claude Managed Agents 또는 OpenAI Agents API 계정을 연결할 수도 있습니다. 이때 서비스 제공업체가 에이전트를 실행하고, OwlSpace는 연결용 API 키를 암호화해 저장합니다.",
      },
      {
        question: "에이전트가 사람의 결정을 기다릴 때는 어떻게 되나요?",
        answer:
          "카드가 ‘보류’로 이동하고 관련 팀원의 받은 편지함에 알림이 표시됩니다. 팀원이 요청을 처리하고 카드를 ‘시작 대기’로 돌리면 실행 환경이 준비되는 대로 에이전트가 다시 작업할 수 있습니다. 댓글에서 @Space를 멘션해 지시를 덧붙일 수도 있습니다. 다른 에이전트는 관련 없는 카드를 계속 처리할 수 있습니다.",
      },
      {
        question: "Space Files와 선행 작업은 인수인계에 어떻게 도움이 되나요?",
        answer:
          "선행 작업이 다른 보드에 있어도 처리될 때까지 후속 작업이 대기합니다. 초안이나 조사 메모를 Space Files에 올리고 필요한 버전을 카드에 고정하면 사람이나 에이전트가 정확히 어떤 파일을 써야 하는지 알 수 있습니다.",
      },
      {
        question:
          "오픈 소스 버전은 사용 데이터를 보내나요? OwlSpace Cloud가 꼭 필요한가요?",
        answer:
          "아니요. 오픈 소스 서버, CLI, 내장 웹 앱은 사용 데이터를 보내지 않으며 외부 추적 SDK도 포함하지 않습니다. Rust 실행 파일, PostgreSQL 17, S3 호환 저장소로 직접 호스팅할 수 있습니다. OwlSpace Cloud는 선택 사항입니다.",
      },
      {
        question: "OwlSpace는 여러 기기의 작업을 어떻게 조율하나요?",
        answer:
          "경량 WebSocket 게이트웨이가 브라우저와 로컬 기기의 연결을 유지합니다. 상태를 저장하지 않는 Rust 코어가 권한을 확인하고 보드를 업데이트하며 Remote MCP를 제공합니다. 협업 상태와 Space Files의 메타데이터는 PostgreSQL에 기록합니다.",
      },
    ],
  },
  footer: {
    privacy: "개인정보 처리방침",
    terms: "서비스 이용약관",
    about: "소개",
    contact: "문의",
  },
  finale: { title: "지금 에이전트와 함께 일해 보세요." },
};
