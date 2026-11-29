# Deployment Snapshot Generation and Versioning Operator (DSGVO)

## Group 9
- Daniel Paukovits (k12404907, daniel.paukovits@jku.at)
- Thomas Aigner (k12205998, k12205998@students.jku.at)
- Simon Fischer (k12411652, simon.fischer@jku.at)
- Michael Hinterdorfer (k12411630, michael.hinterdorfer@jku.at)

## Definition
The goal is saving revisions of kubernetes deployments in a git repository, visualizing changes and offering rollback capabilities. This is done in a multi part mannor.
- The first part is extracting active deployments from a kubernetes instance and saving the current state in the local repository.
- Once the deployments are available in the VCS the second part (UI) accesses the repository via a shared volume, displays history, offers rollbacks and comparison between revisions.

The result will be an operator implementation and a web application (GUI). In addition to these core results a demo deployment will be setup.

## Scope

| in-scope | out-of-scope |
| --- | --- |
| Versioning of Deployments | Versioning of anything besides Deployments |
| UI for comparing revisions | Synchronization with git-remote |
| UI / action for applying a rollback | Comparison with human-written deployment file |
| Normalization of server generated (API) deployment files | git-reverting |
| Demo with sample deployment and prepared change | |
| White-List filter for namespaces | |
| Rollbacks by re-applying revisions of deployments | |

## Milestones

- **2026-12-02:** Submission of Project Proposal
- **2026-12-18:** MVP Operator watching Deployments and committing normalized YAML to local Git. Web UI functional with revision history, YAML diff view, and rollback action
- **2027-01-02:** Integrated demo scenario complete and documentation finalized
- **2027-01-06:** Final version of Project available in this repo
- **2027-01-13:** Presentation of Project in class

## Responsibilities
- **Simon Fischer**:  Deployment snapshot creation via kubernetes API
- **Michael Hinterdorfer**: Snapshot Cleanup and saving to git repository
- **Daniel Paukovits**: GUI for displaying git history, comparing revisions and allowing rollback
- **Thomas Aigner**: Demo setup (Operator deployment, GUI deployment and sample application deployment)
