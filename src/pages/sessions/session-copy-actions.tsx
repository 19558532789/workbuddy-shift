import type { ComponentProps } from "react";
import { AddLinkedSessionDialog } from "./add-linked-session-dialog";
import { ProjectSyncDialog } from "./project-sync-dialog";

export function SessionCopyActions(props: ComponentProps<typeof AddLinkedSessionDialog>) {
  return (
    <>
      {props.client === "workbuddy" && <ProjectSyncDialog onDone={props.onDone} />}
      <AddLinkedSessionDialog {...props} />
    </>
  );
}
