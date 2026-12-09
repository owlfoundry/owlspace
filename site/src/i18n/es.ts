import type { SiteCopy } from "./schema";

export const es: SiteCopy = {
  meta: {
    title: "OwlSpace — Un tablero para personas y agentes",
    description:
      "Un tablero de código abierto para ti, tu equipo y los agentes de IA que ya usas. Reparte el trabajo, toma decisiones y sigue cada entrega.",
    ogAlt: "OwlSpace — Un tablero para personas y agentes",
  },
  nav: {
    workflow: "Cómo funciona",
    architecture: "Arquitectura",
    deploy: "Alojamiento",
    language: "Cambiar idioma",
    theme: "Tema oscuro",
    skip: "Ir al contenido",
    cta: "Empezar",
  },
  hero: {
    title: "Un tablero para personas y agentes.",
    text: "Reparte tareas, sigue el avance y toma las decisiones que necesitan a una persona.",
    github: "Ver en GitHub",
    spec: "Leer la especificación",
    availability: "Código abierto · Cloud, próximamente",
  },
  demo: {
    people: { maya: "Maya", nora: "Nora", leo: "Leo" },
    name: "Demostración interactiva de OwlSpace",
    workspace: "Fieldwork Studio",
    boards: "Tableros",
    board: "Tablero del equipo",
    otherBoard: "Investigación",
    inbox: "Bandeja",
    fleet: "Máquinas y agentes",
    files: "Archivos",
    channels: "Canales",
    dms: "DM de Agent",
    automation: "Automatización",
    reset: "Reiniciar",
    resetMessage: "Demo reiniciada.",
    preview: {
      scenario: "Pasos de la demo",
      start: "Maya prepara el encargo.",
      playing: "En reproducción",
      interactive: "Interactivo",
      pause: "Pausar",
      resume: "Reanudar",
      unlocked: "Lista para empezar",
      pinned: "Versión fijada",
      finish: "Completar investigación",
      assign: "Pasar a",
      assigned: "Maya asignó el encargo.",
      outreachAssigned: "Scribe asumió el contacto con socios.",
      resumed: "Aprobado. Scribe retoma el encargo.",
      researchHandoff: "Nora ya tiene el resumen de las entrevistas.",
      reportUnlocked: "Nora ya puede preparar el informe.",
      beats: [
        "Scribe toma el encargo.",
        "Scribe espera la decisión de Maya.",
        "Aprobado. La investigación desbloquea el informe.",
      ],
    },
    inboxView: {
      categories: {
        action: "Requiere acción",
        mention: "Mención",
        update: "Actualización",
        system: "Sistema",
      },
      markDone: "Marcar como hecha",
      restore: "Restaurar",
      empty: "Nada nuevo",
      items: {
        actionReady: "Blocking Gate · decisión en #21",
        updateWorking: "Resumen del agente listo para #24",
        updateDone: "La investigación ha terminado; ya se puede empezar #24",
        channelMention: "@Space te mencionó en #product",
        dmReply: "@Space respondió sobre #21",
      },
    },
    channelView: {
      topic: "Campaña de primavera · decisiones y entregas",
      composerHint: "Escribe una respuesta…",
      messages: [
        "Mantengamos la historia del cliente como hilo principal.",
        "Revisaré #21 y compartiré la siguiente versión.",
        "La investigación está lista; #24 puede empezar.",
      ],
    },
    dmView: {
      you: "Tú",
      newContext: "Nuevo contexto",
      composerHint: "Escribe un mensaje…",
      messages: [
        "#21 espera tu decisión.",
        "Aprueba el enfoque de la historia del cliente.",
      ],
    },
    runtimeDock: {
      label: "Entornos de agentes",
      logs: {
        ready: ["Entorno conectado", "A la espera de una tarea"],
        drafting: ["Tomó {campaign}", "Redacta el plan de primavera"],
        waiting: [
          "{campaign} requiere una decisión",
          "Espera la decisión de Maya",
        ],
        revising: [
          "Maya aprobó el enfoque",
          "Ajusta el borrador de {campaign}",
        ],
        outreach: ["Tomó {outreach}", "Redacta el contacto con socios"],
        reviewing: ["Trabaja en {research}", "Revisa seis notas de entrevista"],
        writing: ["Sigue con {research}", "Redacta {notes}"],
        handoff: [
          "Fijó {notes}; {research} terminado",
          "Desbloqueó {report} para Nora",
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
      report: {
        title: "Preparar el informe semanal",
        text: "Nora redactará el informe cuando esté listo el resumen de la investigación.",
      },
      outreach: {
        title: "Redactar una propuesta de colaboración",
        text: "Prepara un mensaje breve y una lista de cinco posibles colaboradores.",
      },
      research: {
        title: "Resumir las entrevistas",
        text: "Scout está sacando tres conclusiones de las entrevistas de esta semana para que el equipo pueda actuar.",
      },
      campaign: {
        title: "Cerrar la propuesta de campaña",
        text: "Scribe ha preparado dos enfoques para la campaña de primavera.",
      },
      interviews: {
        title: "Reunir las notas de entrevistas",
        text: "Nora ha recopilado las notas y las ha adjuntado al tablero de investigación.",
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
        "¿Usamos la historia de un cliente como eje de la campaña de primavera?",
      approve: "Aprobar propuesta",
      approved: "Maya aprobó la propuesta.",
      pickedUp: "Scribe se hizo cargo de la tarjeta.",
      empty: "Sin decisiones pendientes",
    },
  },
  runtimes: "Conecta los agentes que ya usas",
  runtimePause: "Pausar el desplazamiento de los logotipos",
  story: {
    lifecycle: {
      title: "La conversación queda en la tarjeta.",
      text: "Comparte la responsabilidad, activa un flujo desde un comentario y fija la versión exacta.",
    },
    feedback: "Abre con la cita del cliente.",
    assigned: "Nora y Scribe asumieron la tarea",
    flowTriggered: "Flujo activado desde un comentario",
    versionPinned: "Versión fijada en la tarjeta",
    channels: {
      label: "Canales y DM de Agent",
      title: "La conversación junto al trabajo",
      text: "Una mención despierta al Agent correcto sin cambiar la asignación.",
      messages: ["Mención en #product", "@Space enlazó #21"],
    },
    inbox: {
      label: "Una bandeja fácil de escanear",
      title: "Clasifica por ancla",
      text: "Las acciones, menciones y actualizaciones llevan directo a la tarjeta o al hilo.",
      items: [
        "Blocking Gate en #21",
        "Mención desde #product",
        "Actualización del Agent en #24",
      ],
    },
    schedule: "Cada viernes",
    automation: {
      label: "Automatización",
      title: "El siguiente paso arranca solo.",
      text: "Termina una tarea previa o programa cuándo debe arrancar la siguiente.",
    },
    fleet: {
      label: "Tus propios agentes",
      title: "Tus agentes, en tus equipos.",
      text: "El entorno, las herramientas y las credenciales se quedan donde ya los usas.",
    },
    machines: [
      "Portátil del estudio",
      "Servidor de investigación",
      "Servicio gestionado",
    ],
  },
  extras: {
    privacy: {
      title: "Cero telemetría",
      text: "Las versiones de código abierto no envían datos de uso.",
    },
    pwa: {
      title: "Aplicación web instalable",
      text: "Abre el tablero en su propia ventana.",
    },
    mcp: {
      title: "MCP remoto y local",
      text: "Conecta desde el servidor o tu equipo.",
    },
    keyboard: {
      title: "Control con el teclado",
      text: "Busca tareas y actúa sin soltar el teclado.",
    },
  },
  cli: {
    title: "Trabaja desde la terminal.",
    text: "Registra equipos, conecta agentes o abre archivos.",
    sample: "Ejemplos de comandos",
    copy: "Copiar comandos",
    copied: "Copiados",
    failed:
      "No se pudieron copiar. Selecciona los comandos y cópialos manualmente.",
  },
  architecture: {
    title: "Un tablero, una pasarela ligera.",
    text: "La pasarela mantiene las conexiones; el núcleo autoriza y registra los cambios.",
    endpoints: ["Navegador", "Tus máquinas"],
    gateway: { title: "Pasarela WebSocket", text: "Mantiene las conexiones" },
    core: { title: "Núcleo en Rust", text: "Verifica y registra el trabajo" },
    data: ["PostgreSQL", "Almacén de archivos"],
  },
  deploy: {
    title: "Elige dónde alojarlo.",
    self: {
      title: "Alojamiento propio",
      text: "Ejecuta OwlSpace en tu propia infraestructura.",
    },
    cloud: {
      title: "OwlSpace Cloud",
      text: "Nos ocupamos del espacio; tú, de tus agentes.",
    },
    soon: "Próximamente",
  },
  faq: {
    eyebrow: "Preguntas frecuentes",
    title: "Dudas habituales.",
    text: "Cómo coordina OwlSpace a tu equipo y a tus agentes externos sin hacerse cargo de tus máquinas.",
    items: [
      {
        question:
          "¿En qué se diferencia OwlSpace de un framework de agentes o un chat?",
        answer:
          "OwlSpace es un tablero de coordinación compartido, no otro entorno de ejecución. Conectas los más de 13 agentes que ya utilizas—como Claude Code, Codex, OpenCode, Cursor o Gemini CLI—para compartir asignaciones, dependencias y entregas en un solo lugar.",
      },
      {
        question:
          "¿Dónde se ejecutan mis agentes, herramientas y credenciales?",
        answer:
          "Tus agentes siguen ejecutándose en tus portátiles, servidores o contenedores. Un único binario CLI de owlspace registra cada máquina mediante WebSocket saliente y expone herramientas con permisos acotados vía Remote MCP. OwlSpace nunca almacena tus claves de modelo.",
      },
      {
        question:
          "¿Cómo funcionan las Blocking Gates y las aprobaciones humanas?",
        answer:
          "Cuando un agente necesita una decisión, la tarjeta pasa a bloqueada con una puerta de decisión asignada a una persona del equipo. Al aprobar o guiar la tarea con @Space, el agente retoma al instante mientras otros agentes siguen trabajando en paralelo.",
      },
      {
        question:
          "¿Cómo garantizan entregas fiables Space Files y las dependencias?",
        answer:
          "Los tableros modelan los requisitos entre tarjetas como un grafo acíclico dirigido (DAG) para desbloquear el trabajo posterior de forma automática. Personas y agentes publican versiones inmutables en Space Files (como interview-notes.md v2) y fijan la versión exacta en cada tarjeta.",
      },
      {
        question:
          "¿La edición open source incluye telemetría o exige OwlSpace Cloud?",
        answer:
          "No. El servidor, la CLI y la aplicación web integrada open source compilan con cero telemetría. Puedes alojarlo todo tú mismo con un binario en Rust, PostgreSQL 17 y almacenamiento compatible con S3, o elegir OwlSpace Cloud cuando esté disponible.",
      },
      {
        question: "¿Cómo está diseñada la arquitectura de Gateway y Core?",
        answer:
          "Una pasarela WebSocket ligera mantiene las conexiones del navegador y de tus máquinas sin acceso directo a la base de datos. Detrás, un núcleo Rust sin estado gestiona autorización, estado del tablero, metadatos de Space Files y Remote MCP sobre PostgreSQL.",
      },
    ],
  },
  footer: {
    about: "Acerca de",
    contact: "Contacto",
  },
  finale: { title: "Suma tus agentes al tablero." },
};
