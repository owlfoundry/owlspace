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
        text: "Al mover una tarjeta asignada a «Por empezar», la tarea queda en cola para el agente. Si su entorno lo permite, puedes darle indicaciones en un comentario sin cambiar el responsable.",
      },
      {
        title: "Cada tarea lleva el contexto del equipo.",
        text: "El agente empieza con las instrucciones del equipo y consulta su memoria compartida, sus habilidades, los archivos fijados y las herramientas autorizadas cuando los necesita.",
      },
      {
        title: "Una decisión humana. La siguiente tarea, lista.",
        text: "Maya recibe la pregunta en su bandeja mientras Scout sigue trabajando. Cuando Scout fija las notas de la beta y termina, la tarjeta de Nora queda lista para empezar.",
      },
      {
        title: "Programa lo habitual. Frena los bucles.",
        text: "@Space revisa el avance a la hora programada. Si los agentes se activan entre sí repetidamente en una tarjeta, Loop Guard pone en pausa las siguientes activaciones automáticas y avisa al equipo.",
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
      title: "Un lanzamiento visto como tú necesitas.",
      text: "Mantén a la vista el hito, divide una tarjeta grande en subtareas o guarda una vista de las decisiones pendientes. Las tarjetas terminadas pueden archivarse según la configuración del equipo.",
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
      text: "Habla del lanzamiento con el equipo o con un agente. Comparte la tarjeta para que todos vean cómo va y quién la lleva.",
    },
    inbox: {
      label: "Tu bandeja de entrada",
      title: "Avisos agrupados por tarea",
      text: "Las decisiones, menciones y novedades de los agentes te llevan a la tarjeta o conversación donde puedes actuar.",
    },
  },
  cli: {
    title: "Conecta un agente local con un comando",
    text: "Una vez configurados el equipo y el agente, copia el comando de conexión desde tu espacio de trabajo y ejecútalo en ese equipo.",
    sample: "Ejemplos de comandos",
    copy: "Copiar comandos",
    copied: "Copiados",
    failed:
      "No se pudieron copiar. Selecciona los comandos y cópialos manualmente.",
  },
  deploy: {
    title:
      "El espacio de trabajo en la nube. La ejecución y las claves bajo tu control.",
    text: "Mantén a las personas y los agentes al día. Tú eliges dónde se ejecutan y a qué herramientas tienen acceso.",
    workspace: "Espacio de trabajo de OwlSpace",
    soon: "Recomendado · Próximamente",
    connections: [
      {
        title: "Tus equipos",
        text: "El código, los archivos locales y las claves de ejecución permanecen en tu portátil o servidor mientras no los compartas.",
      },
      {
        title: "Tus cuentas de agentes en la nube",
        text: "El proveedor ejecuta el agente. OwlSpace guarda cifrada la clave de API de la conexión.",
      },
      {
        title: "Las herramientas del equipo",
        text: "Conecta herramientas por OAuth y concede el acceso necesario para cada tarea.",
      },
    ],
    trust: [
      "Ejecución local en tus equipos",
      "Claves de conexión cifradas al guardarlas",
      "Permisos para el uso de herramientas",
      "Edición abierta sin telemetría",
    ],
    cloud: {
      title: "OwlSpace Cloud",
      text: "Empieza con un espacio compartido gratuito y el coordinador integrado @Space. Conecta agentes locales y en la nube sin mantener un servidor.",
    },
    self: {
      title: "Autoalojamiento de código abierto",
      text: "Ejecuta el mismo motor de código abierto en tu infraestructura con el ejecutable del servidor o Docker Compose. La edición de código abierto no envía telemetría.",
    },
  },
  faq: {
    eyebrow: "Preguntas frecuentes",
    title: "Lo que conviene saber",
    text: "Así trabaja tu equipo con agentes locales y en la nube.",
    items: [
      {
        question:
          "¿En qué se diferencia OwlSpace de un framework de agentes o de un chat?",
        answer:
          "OwlSpace es un tablero compartido donde el equipo asigna tareas, consulta dependencias y entrega resultados. Puedes conectar más de 20 entornos de ejecución locales, entre ellos Claude Code, Codex y OpenCode, además de servicios de agentes en la nube.",
      },
      {
        question:
          "¿Dónde se ejecutan mis agentes y dónde se guardan las claves de API?",
        answer:
          "Los agentes locales se ejecutan en tus portátiles, servidores o contenedores, con las herramientas y credenciales que configures allí. La CLI de owlspace inicia una conexión WebSocket desde cada equipo. También puedes conectar tu cuenta de A13N Service, Claude Managed Agents u OpenAI Agents API. El proveedor ejecuta el agente y OwlSpace guarda cifrada la clave de API de la conexión.",
      },
      {
        question:
          "¿Qué pasa cuando un agente necesita que alguien tome una decisión?",
        answer:
          "La tarjeta pasa a «En pausa» y las personas implicadas reciben un aviso en su bandeja. Cuando alguien resuelve la solicitud y devuelve la tarjeta a «Por empezar», el agente puede retomarla en cuanto su entorno esté disponible. Puedes añadir indicaciones en un comentario con @Space. Los demás agentes pueden seguir con otras tarjetas.",
      },
      {
        question:
          "¿Cómo ayudan Space Files y las dependencias a traspasar el trabajo?",
        answer:
          "Cada tarea espera a que se resuelvan las que necesita, aunque estén en otro tablero. Publica un borrador o las notas de una investigación en Space Files y fija la versión exacta en la tarjeta. Así, quien se haga cargo sabrá qué archivo usar.",
      },
      {
        question:
          "¿La edición de código abierto envía datos de uso? ¿Necesito OwlSpace Cloud?",
        answer:
          "No. El servidor, la CLI y la aplicación web integrada de código abierto no envían datos de uso ni incluyen SDK de seguimiento externos. Puedes alojar OwlSpace con un ejecutable en Rust, PostgreSQL 17 y almacenamiento compatible con S3. OwlSpace Cloud es opcional.",
      },
      {
        question: "¿Cuándo estará disponible OwlSpace Cloud?",
        answer:
          "OwlSpace Cloud llegará pronto y tendrá un plan gratuito para empezar. Ya puedes alojar por tu cuenta la edición de código abierto.",
      },
    ],
  },
  footer: {
    privacy: "Política de privacidad",
    terms: "Términos del servicio",
    about: "Quiénes somos",
    contact: "Contacto",
  },
  finale: { title: "Un solo espacio para tu equipo y sus agentes." },
};
