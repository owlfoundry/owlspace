# Public copy glossary

Use the terms below in site copy. Describe what people see or do instead of naming implementation concepts such as Fleet, Blocking Gate, anchor, or Flow. Preserve product names (`OwlSpace`, `OwlSpace Cloud`), runtime and provider names, CLI commands, `space://` paths, and license identifiers.

| Locale  | Board   | Card    | Agent        | Decision request    | Space Files   |
| ------- | ------- | ------- | ------------ | ------------------- | ------------- |
| `en`    | board   | card    | agent        | Decision needed     | Space Files   |
| `zh`    | 看板    | 卡片    | Agent        | 人工决策            | Space Files   |
| `zh-tw` | 看板    | 任務卡  | Agent        | 等待人工決策        | Space Files   |
| `ja`    | ボード  | カード  | エージェント | 判断待ち            | Space Files   |
| `ko`    | 보드    | 카드    | 에이전트     | 결정 대기           | Space Files   |
| `es`    | tablero | tarjeta | agente       | Decisión pendiente  | Space Files   |
| `pt-br` | quadro  | cartão  | agente       | Decisão pendente    | Space Files   |
| `fr`    | tableau | carte   | agent        | Décision en attente | Space Files   |
| `de`    | Board   | Karte   | Agent        | Entscheidung offen  | Space Files   |
| `ar`    | لوحة    | بطاقة   | وكيل         | بانتظار قرار        | ملفات المساحة |

<!-- prettier-ignore -->
| Locale  | Agents and runtimes sidebar | Inbox grouping title               | DM context reset          |
| ------- | --------------------------- | ---------------------------------- | ------------------------- |
| `en`    | Agents & runtimes           | Grouped by work item               | Reset context             |
| `zh`    | Agent 与运行环境            | 按事项归类处理                     | 重置上下文                |
| `zh-tw` | Agent 與執行環境            | 依事項歸類處理                     | 重設對話                  |
| `ja`    | エージェントと実行環境      | 案件ごとに整理                     | コンテキストをリセット    |
| `ko`    | 에이전트 및 실행 환경       | 업무별로 모아서 보기               | 컨텍스트 초기화           |
| `es`    | Agentes y entornos          | Avisos agrupados por tarea         | Restablecer contexto      |
| `pt-br` | Agentes e ambientes         | Avisos agrupados por tarefa        | Redefinir contexto        |
| `fr`    | Agents et environnements    | Notifications regroupées par tâche | Réinitialiser le contexte |
| `de`    | Agenten & Laufzeiten        | Nach Aufgabe gruppiert             | Kontext zurücksetzen      |
| `ar`    | الوكلاء وبيئات التشغيل       | إشعارات مجمعة حسب المهمة           | إعادة ضبط سياق المحادثة   |

- **Decisions vs. dependencies:** Use the decision label when a card needs someone to respond. A task can also wait on a prerequisite without requesting a decision. Use the localized column names from the dictionary when describing a state change. Returning a card to Ready makes it eligible to run; the agent may need to wait for its runtime.
- **Comments:** Describe the action as starting or asking an agent to work from a comment. The Inbox links to the relevant card or conversation.
- **Files:** Localize the Files sidebar destination. Space Files (ملفات المساحة in Arabic) is the versioned file type inside Files, alongside temporary chat files.
- **Agent execution:** Local agents run on the user's own machines; the CLI connects over an outbound WebSocket. Users can also connect their accounts with A13N Service, Claude Managed Agents, and OpenAI Agents API. The provider executes the cloud agent; OwlSpace stores the connection's provider API key encrypted at rest.
- **Locale conventions:** Use Taiwanese vocabulary for `zh-tw` (such as 裝置, 本機, 串接, and 核准). Use Modern Standard Arabic for `ar`. Isolate LTR identifiers in Arabic prose with `\u2066` / `\u2069`; use `<bdi dir="ltr">` for identifiers rendered separately by a component.
