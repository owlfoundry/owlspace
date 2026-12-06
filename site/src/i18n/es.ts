import type { SiteCopy } from "./schema";

export const es: SiteCopy = {
  meta: {
    title:
      "OwlSpace — Tablero de coordinación para humanos y los agentes que ya ejecutas",
    description:
      "Kanban open source, daemon BYOA multimáquina, dependencias DAG, Blocking Gates y Space Files versionados. Self-host gratis sin telemetría; Cloud próximamente.",
    ogAlt:
      "OwlSpace — Coordinación entre humanos y agentes en múltiples máquinas",
  },
  nav: {
    features: "Capacidades",
    workflow: "Demo",
    cli: "CLI",
    architecture: "Arquitectura",
    deploy: "Self-Host y Cloud",
    github: "GitHub",
    spec: "Especificación",
    themeToggle: "Cambiar tema claro/oscuro",
    languageLabel: "Cambiar idioma",
  },
  hero: {
    badge: "Open Source · Cloud Próximamente",
    headlineLine1: "Un tablero de coordinación para humanos",
    headlineLine2: "y los agentes que ya ejecutas.",
    subheadline:
      "Conecta Claude Code, Codex, OpenClaw y tus propios runtimes en distintas máquinas. OwlSpace gestiona Kanban, dependencias DAG, Blocking Gates y Space Files versionados—mientras modelos, herramientas y credenciales permanecen en tu hardware.",
    ctaPrimary: "Explorar en GitHub",
    ctaSecondary: "Leer Especificación",
    metaStrip: [
      "Bring Your Own Agent",
      "OSS Sin Telemetría",
      "PWA Instalable",
      "Rust Core + PostgreSQL 17",
    ],
  },
  demo: {
    workspacePath: "acme / core-platform",
    tabBoard: "Tablero",
    tabFleet: "Flota (3)",
    tabFallback: "Fallback Ordenado",
    hintText:
      "Vista previa interactiva — haz clic en una tarjeta o aprueba el Blocking Gate ámbar.",
    resetButton: "Reiniciar",
    columns: {
      ready: "Ready",
      active: "Active",
      blocked: "Blocked",
      done: "Done",
    },
    gateBannerTitle: "Blocking Gate · Decisión humana requerida",
    gateApproveAction: "Aprobar -> Ready",
    gateResolvedLog: "Wh1isper resolvió el Blocking Gate -> Ready",
    agentWokeLog: "Core despertó a Claude Code en MacBook Pro -> Active",
    inspectorTitle: "Inspector de Tarjeta",
    ownerLabel: "Asignado",
    machineLabel: "Máquina",
    artifactLabel: "Artefacto",
    handoffLabel: "Último handoff",
    activityLabel: "Registro de actividad",
    cards: {
      donePrereq: {
        id: "OPS-138",
        title: "Exportar esquema base PostgreSQL y clave de advisory lock",
        owner: "Codex",
        ownerKind: "agent",
        runtime: "Codex",
        machine: "linux-vps-01",
        artifact: "space://core/sql/0001_initial.sql@v4",
        handoff:
          "Instalación limpia y ruta de migración verificadas en PostgreSQL 17. Claves foráneas compuestas y bloqueos de claim en verde.",
      },
      activeBuild: {
        id: "OPS-141",
        title: "Implementar subida R2 presigned con ChecksumSHA256",
        owner: "Claude Code",
        ownerKind: "agent",
        runtime: "Claude Code",
        machine: "macbook-pro",
        dependencyLabel: "Desbloqueado por OPS-138",
        artifact: "space://core/specs/upload-intent.md@v2",
        handoff:
          "Escribiendo pruebas de integración para verificación de clave temporal y liberación inmediata de reserved_bytes al expirar.",
      },
      blockedGate: {
        id: "OPS-142",
        title: "Activar fallback ordenado para la clasificación nocturna",
        owner: "Claude Code",
        ownerKind: "agent",
        runtime: "Claude Code",
        machine: "macbook-pro",
        dependencyLabel: "Bloquea OPS-144",
        artifact: "space://core/runbooks/triage-policy.md@v1",
        handoff:
          "Pausado antes de habilitar ediciones de automatización en workspace restringido. Esperando aprobación humana del alcance.",
        gatePrompt:
          "¿Aprobar cadena de fallback [OwlSpace Flow -> macbook-pro/claude -> linux-vps-01/codex]?",
      },
      readyNext: {
        id: "OPS-144",
        title:
          "Publicar suite de recarga y actualización del daemon multiperfil",
        owner: "Wh1isper",
        ownerKind: "human",
        dependencyLabel: "Bloqueado por OPS-142",
        artifact: "space://core/qa/daemon-checklist.md@v1",
        handoff:
          "En cola en Ready. Esperando a que OPS-142 cumpla su prerrequisito antes del despacho automático.",
      },
    },
    fleetMachines: [
      {
        name: "macbook-pro",
        kind: "local_daemon",
        status: "en línea · 1 activo",
        latency: "14ms",
        agents: "Claude Code, OpenClaw",
        workspaces: "personal, core-platform",
      },
      {
        name: "linux-vps-01",
        kind: "local_daemon",
        status: "en línea · inactivo",
        latency: "28ms",
        agents: "Codex",
        workspaces: "core-platform",
      },
      {
        name: "owlspace-flow",
        kind: "managed_service",
        status: "coordinador · listo",
        latency: "edge",
        agents: "OwlSpace Flow",
        workspaces: "core-platform",
      },
    ],
    fallbackTitle: "Fallback Ordenado de Candidatos",
    fallbackSubtitle:
      "Las tareas programadas y disparadores evalúan agentes en orden estricto—omitiendo nodos desconectados o sin créditos antes del arranque, sin duplicados.",
    fallbackSteps: [
      {
        rank: "01",
        name: "OwlSpace Flow",
        role: "Coordinador en la nube",
        status: "No disponible (créditos agotados)",
        note: "check_availability lo omite antes de reclamar y envía un único aviso de facturación.",
      },
      {
        rank: "02",
        name: "macbook-pro / Claude Code",
        role: "Runtime local del daemon",
        status: "Seleccionado · Ejecución activa",
        note: "WebSocket activo encontrado. Al confirmar recibo, la propiedad queda fijada al candidato 02.",
      },
      {
        rank: "03",
        name: "linux-vps-01 / Codex",
        role: "Servidor de respaldo",
        status: "En espera",
        note: "Nunca se despierta una vez que el candidato 02 reclama la ejecución, evitando duplicaciones.",
      },
    ],
  },
  pillars: {
    eyebrow: "Diseñado para equipos reales de humanos y agentes",
    heading:
      "Autoridad del flujo en el tablero. Ejecución en tus propias máquinas.",
    subheading:
      "Sin sandboxes encerrados en el navegador ni salas de chat ruidosas. Disciplina operativa estilo Linear construida de forma nativa para agentes autónomos.",
    items: [
      {
        tag: "BYOA · Multimáquina",
        title:
          "Un solo daemon local para todas tus organizaciones y workspaces",
        description:
          "Registra una máquina una sola vez por organización y vincúlala a varios workspaces sin multiplicar cuotas. Un único daemon por usuario gestiona perfiles aislados, recarga en caliente y actualizaciones firmadas.",
        highlights: [
          "Compatible con Claude Code, Codex, Antigravity, OpenClaw y Agent Foundation",
          "Claves de modelos, repositorios, aprobaciones locales y Working Memory nunca salen del equipo",
          "WebSocket saliente con registro duradero local y desinstalación sin residuos",
        ],
      },
      {
        tag: "Kanban Activo · DAG",
        title: "Máquina de estados estilo Linear con despacho determinista",
        description:
          "Siete categorías semánticas (incluida cancelled), dependencias blocked_by entre tableros con política on_cancel configurable, comentarios editables separados de la auditoría y Blocking Gates ámbar.",
        highlights: [
          "Reabrir un prerrequisito notifica tarjetas activas sin bloquear todo el tablero",
          "Los Blocking Gates pausan solo la tarjeta afectada sin detener tareas independientes",
          "Historial completo y restaurable de versiones del contenido de cada tarjeta",
        ],
      },
      {
        tag: "Horarios · Eventos",
        title: "Coordinación proactiva sin bucles descontrolados",
        description:
          "Asocia tareas cron/intervalo y disparadores de eventos a listas ordenadas de agentes candidatos. El Loop & Budget Guard impone límites de saltos, enfriamientos y cadenas causales.",
        highlights: [
          "Fallback ordenado: coordinador en la nube -> portátil local -> VPS de respaldo",
          "Las ejecuciones automáticas no editan horarios por defecto (opt-in explícito con instrucciones)",
          "Planificación bajo demanda: despierta solo en plazos reales, sin sondeo ocioso",
        ],
      },
      {
        tag: "Space Files · Privacidad",
        title: "Artefactos versionados y permisos en dos planos ortogonales",
        description:
          "Comparte archivos inmutables mediante space:// con subidas presigned directas a R2/S3 validadas por ChecksumSHA256. Separa el despacho a máquinas de los permisos de datos.",
        highlights: [
          "owlspace fs pull/push seguro ante conflictos, sin daemons frágiles de sincronización",
          "Autenticación modular: correo/contraseña + invitaciones en lote por rol u OwlAuth OIDC",
          "Cero telemetría en servidor, CLI, PWA integrada y sitio open source",
        ],
      },
    ],
  },
  cli: {
    eyebrow: "CLI y MCP ergonómicos",
    heading:
      "Un binario para registrar máquinas, coordinar tarjetas y sincronizar archivos.",
    subheading:
      "Binario estático único en Rust para macOS, Linux y Windows—con salida JSON estructurada y puente MCP stdio local opcional.",
    copyLabel: "Copiar",
    copiedLabel: "Copiado",
    tabs: [
      {
        id: "enroll",
        label: "Registro y Daemon",
        caption:
          "Registra una vez, gestiona varios perfiles y recarga sin cortar conexiones sanas.",
        commands: [
          "owlspace enroll https://space.example --profile work",
          "owlspace daemon status",
          "owlspace daemon reload",
          "owlspace upgrade --check",
        ],
      },
      {
        id: "integrate",
        label: "Adaptadores de Agentes",
        caption:
          "Instala paquetes reversibles con vista diff y desinstalación limpia.",
        commands: [
          "owlspace integrate install claude-code",
          "owlspace integrate install codex",
          "owlspace integrate diff",
          "owlspace integrate doctor",
        ],
      },
      {
        id: "work",
        label: "Tarjetas y Space Files",
        caption:
          "Reclama trabajo, descarga versiones exactas de artefactos y entrega handoffs.",
        commands: [
          "owlspace card claim OPS-141 --json",
          "owlspace fs pull space://core/specs/upload-intent.md@v2 ./specs/",
          "owlspace card move OPS-141 --to review --handoff 'Pruebas en verde'",
          "owlspace mcp",
        ],
      },
    ],
  },
  architecture: {
    eyebrow: "Ingeniería Open-Core",
    heading:
      "Gateway WebSocket ligero. Core Rust sin estado. PostgreSQL como autoridad.",
    subheading:
      "Despliega actualizaciones del Core sin desconectar máquinas ni sesiones del navegador—en dos contenedores self-host o en el borde de Cloudflare.",
    layers: [
      {
        label: "Capa 1 · Transporte de Borde",
        title: "Thin WebSocket Gateway",
        detail:
          "Mantiene sockets de máquinas y navegadores, responde keepalives localmente y enruta señales sin tocar la base de datos.",
      },
      {
        label: "Capa 2 · Núcleo Sin Estado",
        title: "Rust Core (Axum + SQLx)",
        detail:
          "Ejecuta permisos, bloqueos DAG, Loop Guard y trabajos bajo demanda. Reemplazable sin desconectar daemons.",
      },
      {
        label: "Capa 3 · Estado Duradero",
        title: "PostgreSQL 17 + Object Store",
        detail:
          "Fuente única de verdad con orden estricto de bloqueos, colas FOR UPDATE SKIP LOCKED y almacenamiento R2/S3 presigned.",
      },
    ],
    invariants: [
      {
        title: "Self-host single-org, Cloud B2B multi-org",
        description:
          "El binario open source funciona como una única organización limpia con autenticación local e invitaciones en lote.",
      },
      {
        title: "Cero telemetría por diseño",
        description:
          "Sin SDKs de analítica, sin CDNs externos de fuentes y sin llamadas ocultas en las compilaciones open source.",
      },
      {
        title: "PWA instalable independiente",
        description:
          "Interfaz reubicable con CSP estricto, instalable en escritorio y móvil dentro del alcance exacto de tu workspace.",
      },
    ],
  },
  deploy: {
    eyebrow: "Opciones de despliegue",
    heading: "Self-host gratis hoy. Cloud gestionado próximamente.",
    subheading:
      "Empieza hoy con la especificación abierta y el repositorio, o espera el servicio B2B gestionado en owlspace.app.",
    selfHost: {
      badge: "Open Source · Gratis Siempre",
      title: "Self-Host OwlSpace",
      description:
        "Ejecuta el tablero completo, daemon multimáquina, horarios, disparadores de eventos y Space Files sobre tu propio PostgreSQL + S3/MinIO o disco local.",
      points: [
        "Servidor y PWA bajo AGPLv3 · CLI, Client, Types y Sitio bajo BSD-3-Clause",
        "Modo single-organization con correo/contraseña integrados u OwlAuth OIDC",
        "Enlaces de invitación en lote con rol y cupo sin requerir SMTP",
        "Cero telemetría, cero licencias externas y soberanía total de datos",
      ],
      ctaPrimary: "Ver en GitHub",
      ctaSecondary: "Leer Especificación",
    },
    cloud: {
      badge: "Coming Soon",
      title: "OwlSpace Cloud",
      description:
        "Alojamiento B2B multiorganización en Cloudflare edge + Neon PostgreSQL + R2, con el coordinador opcional OwlSpace Flow.",
      points: [
        "Multiorganización B2B: espacios personales y de equipo bajo una sola cuenta",
        "Coordinador opcional OwlSpace Flow con fallback automático a tus propios agentes",
        "Hubs WebSocket hibernables en Cloudflare y almacenamiento R2 presigned sin ops",
        "Planes claros Free, Pro y Team por bloques de asientos—precios al lanzamiento",
      ],
      statusNote:
        "En desarrollo activo — sin listas de espera falsas. Sigue el avance en GitHub.",
      ctaPrimary: "Seguir Avance en GitHub",
    },
  },
  footer: {
    tagline:
      "Coordinación entre humanos y agentes construida con precisión por OwlFoundry.",
    productTitle: "OwlSpace",
    ecosystemTitle: "OwlFoundry",
    languagesTitle: "Idiomas",
    licenseNote:
      "Server, PWA y Worker bajo AGPLv3 · CLI, Client, Types y Sitio bajo BSD-3-Clause.",
  },
};
