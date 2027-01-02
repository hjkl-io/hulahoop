import { Fragment } from "react";
import type { HubMilestoneRef } from "../api";
import "./MilestoneOnHub.css";

/** The line on a milestone's page naming the repositories it is a GitHub milestone on; nothing when there are none. */
export default function MilestoneOnHub({ hubMilestones = [] }: { hubMilestones?: HubMilestoneRef[] }) {
  if (hubMilestones.length === 0) return null;
  return (
    <p className="ms-hub">
      Synced to GitHub as a milestone on{" "}
      {hubMilestones.map(({ repository, url }, index) => (
        <Fragment key={url}>
          {index > 0 && ", "}
          <a href={url} target="_blank" rel="noreferrer">
            {repository}
          </a>
        </Fragment>
      ))}
    </p>
  );
}
