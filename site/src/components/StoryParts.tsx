import type { SiteCopy } from "../i18n/schema";
import { DemoIcon, DemoPerson } from "./DemoVisuals";
import { BlockingGate, Card } from "./ui/Primitives";

// Static story fragments that pass React nodes into primitive slots; Astro
// templates cannot hand their own markup to React props.
export function WaitingCard({ demo }: { demo: SiteCopy["demo"] }) {
  return (
    <Card
      identifier="OPS-24"
      title={demo.cards.report.title}
      context={
        <>
          <DemoIcon name="link" />
          {demo.dependency}{" "}
          <bdi className="ui-id" dir="ltr">
            RES-15
          </bdi>
        </>
      }
    >
      <DemoPerson demo={demo} person="nora" />
    </Card>
  );
}

export function GateExample({ demo }: { demo: SiteCopy["demo"] }) {
  return (
    <BlockingGate
      label={demo.gate.label}
      question={demo.gate.question}
      action={
        <span className="ui-button ui-button--decision">
          {demo.gate.approve}
        </span>
      }
    >
      <DemoPerson demo={demo} person="maya" />
    </BlockingGate>
  );
}
