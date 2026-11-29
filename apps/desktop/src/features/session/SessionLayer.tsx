import { useStore } from "../../store";
import { FilePanel } from "./FilePanel";
import { TerminalTab } from "./TerminalTab";

/** All session terminals stay mounted so switching tabs does not kill them; only
 * visibility changes. Unmounting here is what closes a session. */
export function SessionLayer({ activeId }: { activeId: string | null }) {
  const tabs = useStore((state) => state.tabs);
  const filesOpen = useStore((state) => state.filesOpen);
  const toggleFiles = useStore((state) => state.toggleFiles);

  return (
    <>
      {tabs
        .filter((tab) => tab.kind === "session")
        .map((tab) => {
          // A local shell has no SFTP server behind it, so the panel only exists
          // for SSH sessions.
          const showFiles = tab.sessionKind === "ssh" && Boolean(filesOpen[tab.id]);
          return (
            <div
              key={tab.id}
              className={`layer ${showFiles ? "files-on" : ""}`}
              hidden={tab.id !== activeId}
            >
              <TerminalTab tab={tab} active={tab.id === activeId} />
              {showFiles ? (
                <FilePanel sessionId={tab.id} onClose={() => toggleFiles(tab.id, false)} />
              ) : null}
            </div>
          );
        })}
    </>
  );
}