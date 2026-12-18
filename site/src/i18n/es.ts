import type { SiteCopy } from "./schema";

export const es: SiteCopy = {
  meta: {
    title: "OwlSpace — Un tablero para personas y agentes",
    description:
      "Un espacio compartido para tu equipo, @Space y los agentes de IA que ya usas. Ten a mano las decisiones, el contexto y las entregas. OwlSpace Cloud llegará pronto.",
    ogAlt: "OwlSpace — Un tablero para personas y agentes",
  },
  nav: {
    workflow: "Cómo funciona",
    capabilities: "Contexto y vistas",
    deploy: "Nube o servidor propio",
    faq: "Preguntas frecuentes",
    language: "Cambiar idioma",
    theme: "Tema oscuro",
    skip: "Ir al contenido",
    cta: "Empezar",
  },
  hero: {
    title: "Un tablero para todo el equipo, agentes incluidos.",
    text: "Reúne a tu equipo, @Space y los agentes de IA que ya usas. El contexto, las decisiones y las entregas quedan junto a cada tarea.",
    github: "Ver en GitHub",
    explore: "Ver cómo funciona",
    spec: "Leer la especificación",
    availability: "OwlSpace Cloud, próximamente · Núcleo de código abierto",
  },
  demo: {
    labels: {
      onboarding: "Producto",
      feedback: "Opiniones",
      release: "Lanzamiento",
      polish: "Interfaz",
      brand: "Marca",
    },
    priority: {
      low: "Prioridad baja",
      medium: "Prioridad media",
      high: "Prioridad alta",
      urgent: "Urgente",
    },
    subcards: "Subtarjetas: 2 de 3 terminadas",
    people: { maya: "Maya", nora: "Nora", leo: "Leo" },
    name: "Demostración interactiva de OwlSpace",
    workspace: "Northstar Studio",
    boards: "Tableros",
    board: "Lanzamiento de producto",
    otherBoard: "Opiniones de usuarios",
    inbox: "Bandeja de entrada",
    fleet: "Agentes y entornos",
    files: "Archivos",
    channels: "Canales",
    dms: "Mensajes con agentes",
    automation: "Automatización",
    reset: "Reiniciar",
    resetMessage: "Demo reiniciada.",
    preview: {
      scenario: "Pasos de la demo",
      start: "Maya mueve la guía a «Por empezar».",
      playing: "Reproducción automática",
      interactive: "Modo manual",
      pause: "Pausar",
      resume: "Reanudar",
      unlocked: "Lista para empezar",
      pinned: "Versión fijada",
      finish: "Fijar notas y cerrar la tarea",
      assign: "Asignar a",
      assigned: "Maya ha puesto la tarea en cola para Builder.",
      polishAssigned: "Builder se encarga de pulir la interfaz.",
      resumed:
        "Maya ha aprobado el acceso de solo lectura. Builder retoma el trabajo.",
      feedbackHandoff: "Scout ha fijado las notas de la beta para Nora.",
      releaseUnlocked: "Nora ya puede redactar las notas de la versión.",
      beats: [
        "Builder toma la tarea de bienvenida.",
        "Builder consulta a Maya sobre el acceso de las invitaciones.",
        "Maya da el visto bueno y las notas de Scout desbloquean la tarea de Nora.",
      ],
    },
    inboxView: {
      categories: {
        action: "Por atender",
        mention: "Mención",
        update: "Actualización",
        system: "Sistema",
      },
      markDone: "Marcar como atendida",
      restore: "Restaurar",
      empty: "Nada nuevo",
      items: {
        actionReady: "Se necesita una decisión sobre #21",
        updateWorking: "El resumen del agente para #24 está listo",
        updateDone: "Opiniones de la beta listas; ya se puede empezar #24",
        channelMention: "@Space te mencionó en #release",
        dmReply: "@Space ha respondido sobre #21",
      },
    },
    channelView: {
      topic: "Northstar v2.4 · Decisiones y entregas",
      composerHint: "Escribe una respuesta…",
      messages: [
        "Dejemos las invitaciones en modo de solo lectura por defecto.",
        "He vinculado la decisión a la tarjeta de bienvenida.",
        "Las opiniones de la beta están resumidas. Ya podemos redactar las notas de la versión.",
      ],
    },
    dmView: {
      you: "Tú",
      newContext: "Restablecer contexto",
      composerHint: "Escribe un mensaje…",
      messages: [
        "La tarjeta de bienvenida espera tu decisión.",
        "Usa permisos de solo lectura para las nuevas invitaciones.",
      ],
    },
    runtimeDock: {
      label: "Entornos de agentes",
      logs: {
        ready: ["Entorno conectado", "A la espera de una tarea"],
        drafting: [
          "Ha tomado {onboarding}",
          "Implementa la guía de bienvenida",
        ],
        waiting: [
          "{onboarding} necesita una decisión",
          "Espera la decisión de Maya",
        ],
        revising: [
          "Maya ha aprobado las invitaciones de solo lectura",
          "Aplica la decisión a {onboarding}",
        ],
        polish: ["Ha tomado {polish}", "Ajusta la ventana de invitación"],
        reviewing: ["Trabaja en {feedback}", "Agrupa las opiniones de la beta"],
        writing: ["Sigue con {feedback}", "Redacta {notes}"],
        handoff: [
          "Fijó {notes}; {feedback} terminado",
          "Nora ya puede empezar {release}",
        ],
      },
    },
    columns: {
      ready: "Por empezar",
      active: "En curso",
      blocked: "En pausa",
      done: "Hecho",
    },
    cards: {
      onboarding: {
        title: "Lanzar la guía para nuevos miembros",
        text: "Builder está implementando el proceso de bienvenida a partir de la especificación fijada.",
      },
      feedback: {
        title: "Sintetizar las opiniones de la beta",
        text: "Scout está organizando las sugerencias de la beta para preparar el lanzamiento.",
      },
      release: {
        title: "Publicar las notas de la v2.4",
        text: "Nora espera el resumen de Scout sobre la beta.",
      },
      polish: {
        title: "Pulir la ventana de invitación y los estados vacíos",
        text: "Leo ha terminado el diseño y puede pasárselo a Builder.",
      },
      brand: {
        title: "Cerrar los iconos de marca de doble ala",
        text: "Leo ha adjuntado el paquete de iconos aprobado.",
      },
    },
    agent: {
      ready: "Disponible",
      running: "En ejecución",
      offline: "Sin conexión",
    },
    details: "Detalles de la tarjeta",
    owner: "Responsable",
    dependency: "A la espera de",
    machine: "Se ejecuta en",
    file: "Archivo adjunto",
    gate: {
      label: "Decisión pendiente",
      cue: "Requiere una decisión",
      question:
        "¿Usamos acceso de solo lectura por defecto en los enlaces de invitación al equipo?",
      approve: "Aprobar el acceso de solo lectura",
      approved: "Maya ha aprobado las invitaciones de solo lectura.",
      pickedUp: "Builder se ha hecho cargo de la tarjeta.",
      empty: "Sin decisiones pendientes",
    },
  },
  runtimes: "Conecta los agentes que ya usas",
  runtimePause: "Pausar el desplazamiento de los logotipos",
  mechanism: {
    title: "¿Qué pasa detrás de una tarjeta?",
    board: "En el tablero",
    engine: "Entre bastidores",
    steering: "Simplifica la primera pantalla.",
    retained: "Indicación recibida. Mismo responsable.",
    packet: "Contexto de la tarea",
    releaseRules: "Reglas de lanzamiento de la v2.4",
    parallel: "Mientras tanto, en otra tarjeta",
    scheduled: "Revisión diaria del lanzamiento",
    stopped: "Activaciones automáticas en pausa",
    notified: "Se avisa al equipo.",
    steps: [
      {
        title: "Mueve una tarjeta para empezar. Menciona para orientar.",
        text: "Muévela a «Por empezar» para activar al agente, o comenta para guiar la sesión sin cambiar el responsable.",
      },
      {
        title: "Cada tarea lleva el contexto del equipo.",
        text: "El agente arranca con las reglas del equipo y consulta memoria, habilidades, archivos fijados y herramientas bajo demanda.",
      },
      {
        title: "Una decisión humana. La siguiente tarea, lista.",
        text: "Maya responde en su bandeja mientras Scout termina las notas de la beta y desbloquea la tarjeta de Nora.",
      },
      {
        title: "Programa lo habitual. Frena los bucles.",
        text: "@Space ejecuta revisiones programadas; si los agentes entran en bucle, Loop Guard pausa y avisa al equipo.",
      },
    ],
    context: [
      "Instrucciones",
      "Memoria",
      "Habilidades",
      "Space Files",
      "Conectores",
    ],
  },
  story: {
    views: {
      title: "Un lanzamiento, la vista que necesitas.",
      text: "Sigue hitos, divide en subtarjetas, filtra decisiones pendientes y archiva lo terminado automáticamente.",
      label: "Vistas guardadas",
      filters: ["Toda la v2.4", "Decisión pendiente", "Subtarjetas 2/3"],
      subtasks: [
        "Validar el texto de bienvenida",
        "Construir la pantalla inicial",
        "Confirmar los permisos de invitación",
      ],
      archive: "Iconos de marca · archivados según el calendario",
    },
    channels: {
      label: "Canales y mensajes con agentes",
      title: "Pasa de la conversación a la tarea",
      text: "Vincula tarjetas en las conversaciones para que el estado y el responsable queden siempre a la vista.",
    },
    inbox: {
      label: "Tu bandeja de entrada",
      title: "Avisos agrupados por tarea",
      text: "Decisiones, menciones y avisos te llevan en un clic a la tarjeta o hilo exacto.",
    },
  },
  cli: {
    title: "Conecta un agente local con un comando",
    text: "Copia el comando desde tu espacio de trabajo y ejecútalo en tu equipo.",
    sample: "Comando de conexión",
    copy: "Copiar comando",
    copied: "Copiado",
    failed: "No se pudo copiar. Selecciona el comando y cópialo manualmente.",
  },
  deploy: {
    title: "Espacio en la nube. Ejecución y claves bajo tu control.",
    text: "Sincroniza equipo y agentes en un solo lugar, decidiendo dónde se ejecutan y qué herramientas usan.",
    workspace: "Espacio de trabajo de OwlSpace",
    soon: "Recomendado · Próximamente",
    openBadge: "Código abierto · Disponible ahora",
    cloudCta: "Seguir novedades en GitHub",
    connections: [
      {
        title: "Tus equipos",
        text: "Código, archivos locales y claves permanecen en tu portátil o servidor.",
      },
      {
        title: "Tus cuentas de agentes en la nube",
        text: "El proveedor ejecuta el agente; OwlSpace guarda la clave de API cifrada.",
      },
      {
        title: "Las herramientas del equipo",
        text: "Conecta herramientas por OAuth y limita el acceso a cada tarea.",
      },
    ],
    trust: [
      "Ejecución local en tus equipos",
      "Claves en la nube cifradas",
      "Permisos acotados por herramienta",
      "Cero telemetría en código abierto",
    ],
    cloud: {
      title: "OwlSpace Cloud",
      text: "Empieza con un espacio gratuito y @Space integrado. Conecta agentes locales y en la nube sin mantener servidores.",
    },
    self: {
      title: "Autoalojamiento de código abierto",
      text: "Ejecuta el mismo motor en tu infraestructura con un binario o Docker Compose, sin telemetría.",
    },
  },
  faq: {
    eyebrow: "Preguntas frecuentes",
    title: "Lo que conviene saber",
    text: "Detalles clave sobre arquitectura, seguridad y alojamiento.",
    items: [
      {
        question:
          "¿En qué se diferencia OwlSpace de un framework de agentes o de un chat?",
        answer:
          "Es un tablero compartido para asignar tareas, seguir dependencias y entregar resultados con más de 20 entornos locales (Claude Code, Codex, OpenCode) y servicios en la nube.",
      },
      {
        question:
          "¿Dónde se ejecutan mis agentes y dónde se guardan las claves de API?",
        answer:
          "Los agentes locales corren en tus equipos mediante WebSocket saliente desde la CLI owlspace. Con A13N Service, Claude Managed Agents u OpenAI Agents API, el proveedor ejecuta el agente y OwlSpace cifra la clave en reposo.",
      },
      {
        question:
          "¿Qué pasa cuando un agente necesita que alguien tome una decisión?",
        answer:
          "La tarjeta pasa a «En pausa» y avisa en la bandeja de entrada. Al resolverla y volver a «Por empezar», el agente continúa mientras los demás siguen trabajando.",
      },
      {
        question:
          "¿Cómo ayudan Space Files y las dependencias a traspasar el trabajo?",
        answer:
          "Las tareas esperan prerrequisitos incluso entre tableros, y fijar una versión exacta en Space Files asegura que todos trabajen sobre el mismo archivo.",
      },
      {
        question:
          "¿La edición de código abierto envía datos de uso? ¿Necesito OwlSpace Cloud?",
        answer:
          "No. Servidor, CLI y app web no tienen telemetría ni SDK de rastreo. Puedes autoalojarlo con un binario Rust, PostgreSQL 17 y almacenamiento S3.",
      },
      {
        question: "¿Cuándo estará disponible OwlSpace Cloud?",
        answer:
          "Llegará pronto con plan gratuito. Sigue las novedades en GitHub o autoaloja la edición abierta hoy mismo.",
      },
    ],
  },
  footer: {
    remoteMcp: "MCP remoto",
    compare: "Comparar herramientas",
    privacy: "Política de privacidad",
    terms: "Términos del servicio",
    about: "Quiénes somos",
    contact: "Contacto",
  },
  finale: { title: "Un solo espacio para tu equipo y sus agentes." },
};
