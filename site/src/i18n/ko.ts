import type { SiteCopy } from "./schema";

export const ko: SiteCopy = {
  meta: {
    title:
      "OwlSpace — 팀과 AI 에이전트를 위한 클라우드 및 오픈 소스 워크스페이스",
    description:
      "여러 기기의 Claude Code, Codex, Gemini CLI, OpenCode를 하나의 보드, 채널, 받은 편지함에서 조율하세요. OwlSpace Cloud 또는 오픈 소스 자체 호스팅을 지원합니다.",
    ogAlt: "OwlSpace — 사람과 에이전트가 함께 쓰는 보드",
  },
  nav: {
    workflow: "작동 방식",
    capabilities: "업무 맥락과 보기",
    deploy: "클라우드와 자체 호스팅",
    faq: "자주 묻는 질문",
    language: "언어 변경",
    theme: "다크 테마",
    skip: "본문으로 건너뛰기",
    cta: "시작하기",
  },
  hero: {
    title: "나와 팀, 에이전트를 하나의 보드로.",
    text: "작은 팀부터 한 조직의 여러 팀까지, Claude Code, Codex, Gemini CLI, OpenCode를 계속 사용하면서 하나의 보드에서 협업하세요.",
    trust: [
      "로컬 런타임 키는 내 기기에 보관",
      "CLI는 아웃바운드 WebSocket 사용",
    ],
    github: "GitHub에서 보기",
    explore: "작동 방식 보기",
    spec: "설계 명세 읽기",
    availability: "OwlSpace Cloud 정식 출시",
  },
  demo: {
    labels: {
      onboarding: "제품",
      feedback: "피드백",
      release: "출시",
      polish: "UI",
      brand: "브랜드",
    },
    priority: {
      low: "낮은 우선순위",
      medium: "보통 우선순위",
      high: "높은 우선순위",
      urgent: "긴급",
    },
    subcards: "하위 카드 3개 중 2개 완료",
    people: { maya: "마야", nora: "노라", leo: "레오" },
    name: "OwlSpace 체험판",
    workspace: "노스스타 스튜디오",
    boards: "보드",
    board: "제품 출시",
    otherBoard: "사용자 피드백",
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
      hint: [
        "단계를 선택하거나 카드를 여세요.",
        "보드에서 작업을 따라가 보세요.",
        "#21을 열어 변경 사항을 승인하세요.",
      ],
      actionChain: "에이전트가 카드 담당 → 내가 승인 → 작업 재개.",
      start: "마야가 온보딩 카드를 ‘시작 대기’로 옮깁니다.",
      playing: "자동 재생",
      interactive: "직접 조작",
      pause: "일시 정지",
      resume: "계속",
      unlocked: "시작 가능",
      pinned: "고정한 버전",
      finish: "요약을 고정하고 완료",
      assign: "작업 맡기기",
      assigned: "마야가 Builder에게 온보딩을 맡겼습니다.",
      polishAssigned: "Builder가 화면 다듬기를 맡았습니다.",
      resumed: "마야가 읽기 전용 초대를 승인해 Builder가 작업을 재개합니다.",
      feedbackHandoff:
        "Scout가 베타 피드백 요약을 고정해 노라에게 전달했습니다.",
      releaseUnlocked: "노라가 출시 노트를 작성할 수 있습니다.",
      beats: [
        "Builder가 온보딩을 맡습니다.",
        "Builder가 마야에게 초대 권한을 확인합니다.",
        "마야가 승인하고 Scout가 요약을 넘겨 노라의 다음 작업이 열립니다.",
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
        updateDone: "베타 피드백 정리 완료, #24 시작 가능",
        channelMention: "@Space가 #release에서 나를 멘션함",
        dmReply: "@Space가 #21에 대해 답장했습니다",
        systemGuard: "#19의 반복 자동 호출을 일시 정지하고 팀에 알렸습니다",
      },
    },
    channelView: {
      topic: "노스스타 v2.4 · 결정과 인수인계",
      composerHint: "답장 쓰기…",
      messages: [
        "팀 초대는 기본적으로 읽기 전용으로 하죠.",
        "결정 사항을 온보딩 카드에 연결했습니다.",
        "베타 피드백이 정리됐으니 노라가 출시 노트를 시작할 수 있습니다.",
      ],
    },
    dmView: {
      you: "나",
      newContext: "컨텍스트 초기화",
      composerHint: "메시지 쓰기…",
      messages: [
        "온보딩 카드에 결정이 필요합니다.",
        "팀 초대는 기본값을 읽기 전용으로 지정해 주세요.",
      ],
    },
    runtimeDock: {
      label: "에이전트 실행 상태",
      logs: {
        ready: ["실행 환경 연결됨", "배정 대기 중"],
        drafting: ["{onboarding} 맡음", "온보딩 흐름 구현 중"],
        waiting: ["{onboarding}에 결정 필요", "마야의 결정 대기 중"],
        revising: ["마야가 읽기 전용 초대 승인", "{onboarding}에 결정 반영 중"],
        polish: ["{polish} 맡음", "초대 창 다듬는 중"],
        reviewing: ["{feedback} 작업 중", "베타 사용자 피드백 검토 중"],
        writing: ["{feedback} 계속 진행 중", "{notes} 작성 중"],
        handoff: [
          "{notes} 고정, {feedback} 완료",
          "노라가 {release} 시작 가능",
        ],
      },
    },
    columns: {
      ready: "시작 대기",
      active: "진행 중",
      blocked: "보류",
      done: "완료",
    },
    cards: {
      onboarding: {
        title: "새 멤버 온보딩 출시",
        text: "Builder가 고정된 명세를 바탕으로 온보딩 흐름을 구현합니다.",
      },
      feedback: {
        title: "베타 사용자 피드백 정리",
        text: "Scout가 베타 피드백을 출시 전에 확인할 항목으로 정리하고 있습니다.",
      },
      release: {
        title: "v2.4 출시 노트 게시",
        text: "노라가 Scout의 베타 요약을 기다리고 있습니다.",
      },
      polish: {
        title: "초대 창과 빈 화면 다듬기",
        text: "레오가 초안을 마쳐 Builder에게 넘길 수 있습니다.",
      },
      brand: {
        title: "쌍날개 브랜드 아이콘 확정",
        text: "레오가 최종 아이콘 묶음을 첨부했습니다.",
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
      question: "팀 초대 링크의 기본 권한을 읽기 전용으로 할까요?",
      approve: "읽기 전용 초대 승인",
      approved: "마야가 읽기 전용 초대를 승인했습니다.",
      pickedUp: "Builder가 카드를 맡았습니다.",
      empty: "결정이 필요한 카드 없음",
    },
  },
  runtimes: "지금 쓰는 에이전트를 연결하세요",
  runtimeMore: "외 8개",
  mechanism: {
    title: "카드 뒤에서는 어떤 일이 일어날까요?",
    board: "보드에서",
    engine: "보드 뒤의 동작",
    steering: "첫 화면을 더 간단하게 해 주세요.",
    retained: "지시를 받았습니다. 담당자는 그대로입니다.",
    packet: "함께 전달되는 맥락",
    releaseRules: "v2.4 출시 지침",
    parallel: "다른 카드는 계속 진행",
    scheduled: "매일 출시 진행 상황 확인",
    stopped: "자동 호출 일시 정지",
    notified: "팀에 알렸습니다.",
    steps: [
      {
        title: "카드를 옮겨 시작하고, 멘션으로 방향을 조정하세요",
        text: "‘시작 대기’로 옮기면 에이전트에 자동 배정되며, 댓글 멘션으로 담당자 변경 없이 지시를 추가합니다.",
      },
      {
        title: "팀의 규칙과 도구를 함께 전달하세요",
        text: "팀 지침으로 시작하고, 공유 메모리·스킬·고정 파일·권한이 있는 도구를 필요할 때 불러옵니다.",
      },
      {
        title: "사람이 결정하면 다음 작업이 열립니다",
        text: "마야가 받은 편지함에서 결정하는 동안 Scout가 작업을 마치고 노라의 카드를 자동 해제합니다.",
      },
      {
        title: "반복 업무는 예약하고, 루프는 멈춥니다",
        text: "연결한 에이전트에 정기 점검을 예약하세요. 자동 호출이 반복되면 Loop Guard가 일시 정지하고 팀에 알립니다.",
      },
    ],
    context: ["지침", "공유 메모리", "스킬", "Space Files", "커넥터"],
  },
  story: {
    views: {
      title: "같은 출시 작업을 원하는 시점으로.",
      text: "마일스톤 추적, 하위 카드 분할, 결정 대기 필터링과 완료 카드 자동 보관을 지원합니다.",
      label: "저장된 보기",
      filters: ["v2.4 전체", "결정 대기", "하위 카드 2/3"],
      subtasks: ["온보딩 문구 확인", "시작 화면 구현", "팀 초대 권한 확인"],
      archive: "브랜드 아이콘 · 일정에 따라 보관됨",
    },
    channels: {
      label: "채널과 에이전트 메시지",
      title: "논의를 다음 작업에 연결하세요",
      text: "대화에 카드를 바로 공유해 진행 상태와 담당자를 한눈에 확인합니다.",
      builderReply:
        "초대 링크 기본값을 읽기 전용으로 반영했습니다. 검토할 수 있습니다.",
    },
    inbox: {
      label: "받은 편지함",
      title: "업무별로 모아서 보기",
      text: "결정 요청, 멘션, 업데이트를 모아 해당 카드나 스레드로 바로 이동합니다.",
    },
  },
  cli: {
    title: "기기를 워크스페이스에 연결",
    text: "한 번 등록하면 보드에서 에이전트와 협업할 수 있습니다.",
    steps: [
      {
        title: "등록 명령 받기",
        text: "워크스페이스를 열고 설정 → 머신에서 일회용 등록 명령을 복사하세요.",
      },
      {
        title: "내 기기에서 실행",
        text: "CLI가 아웃바운드 WebSocket으로 연결하고 기기에 설치된 런타임을 자동으로 찾습니다.",
      },
      {
        title: "보드에서 작업하기",
        text: "카드를 에이전트에게 맡기고 사람의 판단이 필요하면 팀이 결정합니다.",
      },
    ],
    guide: "플랫폼별 연결 가이드 보기",
  },
  deploy: {
    title: "워크스페이스를 호스팅할 곳을 선택하세요.",
    text: "OwlSpace Cloud를 쓰거나 오픈 소스 버전을 자체 호스팅하세요. 어느 쪽이든 에이전트는 내 기기나 선택한 제공업체에서 실행됩니다.",
    workspace: "OwlSpace 워크스페이스",
    cloudBadge: "관리형 서비스 · owlspace.app",
    openBadge: "오픈 소스 · 지금 바로 사용",
    cloudCta: "OwlSpace Cloud 열기",
    connections: [
      {
        title: "내 기기",
        text: "로컬 작업과 파일, 런타임 자격 증명은 에이전트를 실행하는 기기나 서버에 남습니다.",
      },
      {
        title: "내 클라우드 에이전트 계정",
        text: "공급업체가 에이전트를 실행하고 OwlSpace는 연결 API 키를 암호화 저장합니다.",
      },
      {
        title: "팀이 쓰는 도구",
        text: "도구에 필요한 권한만 부여하고 Remote MCP로 호환되는 클라이언트에서 사용할 수 있습니다.",
      },
    ],
    trust: [
      "로컬 작업은 내 기기에서 실행",
      "클라우드 연결 키 암호화 저장",
      "권한 범위 내 도구 접근",
      "오픈 소스 빌드 텔레메트리 제로",
    ],
    cloud: {
      title: "OwlSpace Cloud",
      text: "관리형 워크스페이스에 기존 에이전트를 연결하세요. Hosted Pages로 Space Files의 보고서와 정적 사이트를 *.owlspace.page에 게시할 수 있습니다.",
    },
    self: {
      title: "오픈 소스 자체 호스팅",
      text: "단일 실행 파일이나 Docker Compose에 PostgreSQL 17과 로컬 볼륨 또는 S3 호환 저장소를 연결해 내 인프라에 배포하세요.",
    },
  },
  faq: {
    eyebrow: "FAQ",
    title: "자주 묻는 질문",
    text: "아키텍처, 보안, 호스팅 핵심 안내.",
    items: [
      {
        question: "OwlSpace는 에이전트 프레임워크나 채팅 앱과 어떻게 다른가요?",
        answer:
          "Claude Code, Codex, Gemini CLI, OpenCode, Kimi Code와 그 밖의 ACP 호환 에이전트를 한 보드에서 조율합니다. 에이전트마다 머신에서 사용할 작업 폴더를 선택할 수 있습니다. 런타임이 지원하면 여러 저장소도 선택할 수 있습니다.",
      },
      {
        question: "에이전트는 어디서 실행되고 API 키는 어디에 저장되나요?",
        answer:
          "로컬 에이전트는 owlspace CLI의 아웃바운드 WebSocket으로 연결되어 내 기기나 컨테이너에서 실행됩니다. A13N Service, Claude Managed Agents, OpenAI Agents API는 공급업체가 실행하며 OwlSpace는 연결 API 키를 암호화해 저장합니다.",
      },
      {
        question: "에이전트가 사람의 결정을 기다릴 때는 어떻게 되나요?",
        answer:
          "카드가 ‘보류’로 이동해 받은 편지함에 알림이 뜹니다. 해결 후 ‘시작 대기’로 되돌리면 재개되며 다른 카드는 중단 없이 진행됩니다.",
      },
      {
        question: "Space Files와 선행 작업은 인수인계에 어떻게 도움이 되나요?",
        answer:
          "다른 보드의 선행 작업이 끝날 때까지 자동 대기하며, Space Files의 정확한 버전을 카드에 고정해 혼선 없이 이어받을 수 있습니다.",
      },
      {
        question:
          "오픈 소스 버전은 사용 데이터를 보내나요? OwlSpace Cloud가 꼭 필요한가요?",
        answer:
          "아니요. 서버·CLI·웹 앱 모두 텔레메트리와 추적 SDK가 없습니다. Rust 바이너리, PostgreSQL 17, 로컬 볼륨 또는 S3 호환 저장소만으로 자체 호스팅할 수 있습니다.",
      },
      {
        question: "OwlSpace Cloud는 어떻게 시작하나요?",
        answer:
          "owlspace.app에서 요금제를 선택하고 쓰던 에이전트를 연결하세요. 내 인프라에 워크스페이스를 두려면 오픈 소스 버전을 자체 호스팅할 수 있습니다.",
      },
    ],
  },
  footer: {
    tagline:
      "팀과 AI 에이전트가 여러 기기에서 함께 쓰는 보드, 채널, 받은편지함.",
    productHeading: "제품",
    guidesHeading: "가이드 및 에이전트",
    openSourceHeading: "오픈 소스",
    legalHeading: "회사 및 약관",
    remoteMcp: "원격 MCP",
    compare: "도구 비교",
    runtimeAccounts: "실행 계정 관리",
    releases: "릴리스 및 CLI",
    security: "보안 정책",
    license: "AGPLv3 & BSD-3-Clause",
    privacy: "개인정보 처리방침",
    terms: "서비스 이용약관",
    about: "소개",
    contact: "일반 문의",
    support: "고객 지원",
    licenseNote: "오픈 코어 · AGPLv3 서버 및 BSD-3-Clause CLI/클라이언트",
  },
  finale: {
    title: "팀과 에이전트가 한곳에서 일을 마무리하세요.",
    text: "OwlSpace Cloud에서 바로 시작하거나 내 인프라에 오픈 소스 서버를 자체 호스팅하세요.",
  },
};
