import { useStore } from "../../store";
import { TerminalTab } from "./TerminalTab";

/** All session terminals stay mounted so switching tabs does not kill them; only
 * visibility changes. Unmounting here is what closes a session. */
export function SessionLayer({ activeId }: { activeId: string | null }) {
  const tabs = useStore((state) => state.tabs);

  return (
    <>
      {tabs
        .filter((tab) => tab.kind === "session")
        .map((tab) => (
          <div key={tab.id} className="layer" hidden={tab.id !== activeId}>
            <TerminalTab tab={tab} active={tab.id === activeId} />
          </div>
        ))}
    </>
  );
}