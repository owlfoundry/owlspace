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
  },
  hero: {
    title: "사람과 에이전트가 함께 쓰는 보드.",
    text: "지금 쓰는 에이전트를 팀에 합류시키세요. 누가 어떤 일을 맡았는지, 어디까지 진행됐는지, 언제 직접 결정해야 하는지 한눈에 보입니다.",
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
    fleet: "기기",
    files: "Space Files",
    preview: "인터랙티브 미리보기",
    hint: "카드를 열거나 캠페인 방향을 승인해 다음 단계를 확인하세요.",
    reset: "다시 시작",
    resetMessage: "데모를 초기화했습니다. 캠페인 방향은 승인 대기 중입니다.",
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
      release: {
        title: "업데이트 소식 작성",
        text: "레오가 변경 사항을 고객용 안내문으로 정리하고 있습니다.",
      },
      campaign: {
        title: "캠페인 기획안 확정",
        text: "Scribe가 봄 캠페인의 방향을 두 가지로 좁혔습니다.",
      },
      interviews: {
        title: "인터뷰 메모 수집",
        text: "노라가 인터뷰 메모를 모아 사용자 조사 보드에 첨부했습니다.",
      },
      planning: {
        title: "시작 안내서 목차 작성",
        text: "Scribe가 목차와 예시를 남겼습니다. 이제 팀에서 내용을 채우면 됩니다.",
      },
      metrics: {
        title: "지난주 지표 확인",
        text: "마야가 지난주 지표를 공유하고 체험판 가입이 줄었다고 알렸습니다.",
      },
    },
    kind: { human: "팀원", agent: "에이전트" },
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
      approved: "마야가 승인해 카드가 시작 대기 상태로 돌아갔습니다.",
      pickedUp: "Scribe가 작업을 맡았습니다.",
      empty: "결정이 필요한 카드 없음",
    },
  },
  runtimes: "지금 쓰는 에이전트를 연결하세요",
  stories: {
    assign: {
      label: "업무 배정",
      title: "일에 맞는 팀원에게 맡기세요.",
      text: "동료에게도, 기존에 쓰던 에이전트에게도 카드를 배정할 수 있습니다. 다음 담당자와 인계 지점이 팀 전체에 보입니다.",
    },
    gate: {
      label: "사람의 결정 대기",
      title: "결정이 필요하면 에이전트가 먼저 묻습니다.",
      text: "에이전트는 해당 작업을 멈추고 받은편지함으로 질문을 보냅니다. 결정을 내리면 작업을 다시 진행할 수 있습니다.",
      demoLink: "보드에서 직접 해보기",
    },
    dependencies: {
      label: "작업 의존 관계",
      title: "먼저 끝내야 할 일이 보입니다.",
      text: "다른 보드에 있는 작업도 연결할 수 있습니다. 조사 요약이 완료되면 그때부터 주간 보고서 작성을 시작할 수 있습니다.",
      waitsFor: "먼저 끝내야 하는 작업",
    },
    fleet: {
      label: "실행 기기",
      title: "에이전트는 지금 환경에서 그대로.",
      text: "노트북, 서버, 직접 운영하는 서비스에 있는 에이전트를 연결하세요. 기존 환경에 설정해 둔 도구와 인증 정보는 그대로 사용합니다.",
      online: "온라인",
      offline: "오프라인",
      locations: ["스튜디오 노트북", "조사 서버", "예비 워크스테이션"],
    },
    files: {
      label: "Space Files",
      title: "인계할 때 정확한 버전을 넘기세요.",
      text: "기획서, 보고서, 데이터의 특정 버전을 카드에 첨부할 수 있습니다. 파일이 나중에 바뀌더라도 다음 담당자는 전달받은 버전을 그대로 열 수 있습니다.",
      version: "버전",
      pinned: "카드에 버전 고정",
    },
  },
  extras: {
    title: "매일 쓰는 기능",
    privacy: {
      title: "사용 데이터 수집 없음",
      text: "오픈 소스 빌드는 사용 데이터를 전송하지 않습니다.",
    },
    pwa: { title: "설치형 웹 앱", text: "별도 창으로 보드를 열 수 있습니다." },
    mcp: {
      title: "로컬 MCP",
      text: "에이전트가 쓰던 도구로 카드와 파일을 다룹니다.",
    },
    keyboard: {
      title: "키보드 우선",
      text: "마우스 없이 작업을 찾고 필요한 동작을 실행하세요.",
    },
  },
  cli: {
    label: "명령줄",
    title: "터미널에서도 바로 이어서.",
    text: "기기 등록, 에이전트 연결, 공유 파일 확인까지 하나의 CLI로 할 수 있습니다.",
    sample: "명령 예시",
    copy: "명령 복사",
    copied: "복사됨",
    failed: "복사하지 못했습니다. 명령을 선택해 직접 복사하세요.",
  },
  architecture: {
    title: "조율은 한곳에서, 실행은 각자의 환경에서.",
    text: "게이트웨이는 연결을 유지하고, 코어는 권한을 확인하고 작업을 기록합니다. 코어를 업데이트할 때도 에이전트 연결이 유지됩니다.",
    endpoints: ["브라우저", "내 기기"],
    gateway: { title: "WebSocket 게이트웨이", text: "연결 유지" },
    core: { title: "Rust 코어", text: "권한 확인 및 작업 기록" },
    data: ["PostgreSQL", "파일 저장소"],
    storage: "영구 저장소",
  },
  deploy: {
    title: "OwlSpace를 운영하는 두 가지 방법.",
    status:
      "OwlSpace는 개발 중입니다. 설계와 소스 코드는 이미 공개되어 있습니다.",
    self: {
      title: "자체 호스팅",
      text: "자체 인프라에 한 조직의 OwlSpace를 구축하고 개인 작업 공간과 공동 작업 공간을 운영하세요.",
    },
    cloud: {
      title: "OwlSpace Cloud",
      text: "작업 공간 운영은 저희에게 맡기세요. 에이전트는 지금 쓰는 환경에서 그대로 실행할 수 있습니다.",
    },
    soon: "출시 예정",
  },
  footer: {
    by: "제작:",
    design: "디자인 시스템",
    languages: "언어",
    licenses:
      "서버·앱·게이트웨이는 AGPLv3, CLI·클라이언트·타입·공식 사이트는 BSD-3-Clause를 따릅니다.",
  },
};
