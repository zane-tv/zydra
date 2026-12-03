//! Android `Activity` lifecycle state machine and task back-stack.

use crate::bundle::Bundle;
use crate::intent::{
    ComponentName, Intent, FLAG_ACTIVITY_CLEAR_TASK, FLAG_ACTIVITY_CLEAR_TOP,
    FLAG_ACTIVITY_NO_HISTORY, FLAG_ACTIVITY_SINGLE_TOP,
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::fmt;
use zydra_types::{ZydraError, ZydraResult};

/// Clean-room Android 14 `Activity` lifecycle states.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityLifecycle {
    Created,
    Started,
    Resumed,
    Paused,
    Stopped,
    Destroyed,
}

impl ActivityLifecycle {
    /// Returns whether a direct single-step transition from `self` to `next` is legal in Android.
    pub fn can_transition_to(self, next: Self) -> bool {
        matches!(
            (self, next),
            (Self::Created, Self::Started)
                | (Self::Created, Self::Destroyed)
                | (Self::Started, Self::Resumed)
                | (Self::Started, Self::Stopped)
                | (Self::Resumed, Self::Paused)
                | (Self::Paused, Self::Resumed)
                | (Self::Paused, Self::Stopped)
                | (Self::Stopped, Self::Started)
                | (Self::Stopped, Self::Destroyed)
        )
    }

    /// Returns the canonical intermediate states required to reach `target` from `self`.
    pub fn path_to(self, target: Self) -> Option<Vec<Self>> {
        if self == target {
            return Some(Vec::new());
        }
        use ActivityLifecycle::*;
        let path: &[Self] = match (self, target) {
            (Created, Started) => &[Started],
            (Created, Resumed) => &[Started, Resumed],
            (Created, Paused) => &[Started, Resumed, Paused],
            (Created, Stopped) => &[Started, Stopped],
            (Created, Destroyed) => &[Destroyed],
            (Started, Resumed) => &[Resumed],
            (Started, Paused) => &[Resumed, Paused],
            (Started, Stopped) => &[Stopped],
            (Started, Destroyed) => &[Stopped, Destroyed],
            (Resumed, Paused) => &[Paused],
            (Resumed, Stopped) => &[Paused, Stopped],
            (Resumed, Destroyed) => &[Paused, Stopped, Destroyed],
            (Paused, Resumed) => &[Resumed],
            (Paused, Stopped) => &[Stopped],
            (Paused, Destroyed) => &[Stopped, Destroyed],
            (Stopped, Started) => &[Started],
            (Stopped, Resumed) => &[Started, Resumed],
            (Stopped, Destroyed) => &[Destroyed],
            _ => return None,
        };
        Some(path.to_vec())
    }
}

impl fmt::Display for ActivityLifecycle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Created => "Created",
            Self::Started => "Started",
            Self::Resumed => "Resumed",
            Self::Paused => "Paused",
            Self::Stopped => "Stopped",
            Self::Destroyed => "Destroyed",
        };
        f.write_str(name)
    }
}

/// Recorded lifecycle transition event for instrumentation, debugging, and unit tests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LifecycleEvent {
    pub activity_id: u64,
    pub component: ComponentName,
    pub from: Option<ActivityLifecycle>,
    pub to: ActivityLifecycle,
    pub timestamp_ms: i64,
}

/// Live record representing an activity instance on the task stack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActivityRecord {
    pub id: u64,
    pub component: ComponentName,
    pub intent: Intent,
    pub state: ActivityLifecycle,
    pub saved_instance_state: Bundle,
    pub pinned_root: bool,
    pub no_history: bool,
    pub result_code: Option<i32>,
    pub result_data: Option<Intent>,
}

/// Android task back-stack managing activity creation, resumption, back navigation, and finish.
#[derive(Debug, Default)]
pub struct ActivityStack {
    next_id: u64,
    stack: Vec<ActivityRecord>,
    lifecycle_log: Vec<LifecycleEvent>,
}

impl ActivityStack {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            stack: Vec::new(),
            lifecycle_log: Vec::new(),
        }
    }

    fn record_event(
        &mut self,
        activity_id: u64,
        component: &ComponentName,
        from: Option<ActivityLifecycle>,
        to: ActivityLifecycle,
    ) {
        self.lifecycle_log.push(LifecycleEvent {
            activity_id,
            component: component.clone(),
            from,
            to,
            timestamp_ms: Utc::now().timestamp_millis(),
        });
    }

    fn transition_record_at(&mut self, index: usize, target: ActivityLifecycle) -> ZydraResult<()> {
        let (id, component, current) = {
            let rec = self
                .stack
                .get(index)
                .ok_or_else(|| ZydraError::Internal("activity stack index out of bounds".into()))?;
            (rec.id, rec.component.clone(), rec.state)
        };

        let steps = current.path_to(target).ok_or_else(|| {
            ZydraError::Runtime(format!(
                "illegal activity lifecycle transition {current} -> {target} for {component}"
            ))
        })?;

        let mut prev = current;
        for step in steps {
            self.stack[index].state = step;
            self.record_event(id, &component, Some(prev), step);
            prev = step;
        }
        Ok(())
    }

    /// Start an explicit [`Intent`] onto the activity stack, advancing lifecycle states cleanly.
    pub fn start_activity(&mut self, intent: Intent) -> ZydraResult<u64> {
        let component = intent.component.clone().ok_or_else(|| {
            ZydraError::Usage(
                "start_activity requires a resolved Intent with a ComponentName".into(),
            )
        })?;
        self.start_resolved_activity(component, intent, false)
    }

    /// Start an activity marked as a pinned root (such as Zydra's built-in Mini-Launcher).
    /// Pressing Back on a pinned root will not destroy it.
    pub fn start_pinned_root(&mut self, intent: Intent) -> ZydraResult<u64> {
        let component = intent.component.clone().ok_or_else(|| {
            ZydraError::Usage(
                "start_pinned_root requires a resolved Intent with a ComponentName".into(),
            )
        })?;
        self.start_resolved_activity(component, intent, true)
    }

    /// Start a pre-resolved component with an intent.
    pub fn start_resolved_activity(
        &mut self,
        component: ComponentName,
        mut intent: Intent,
        pinned_root: bool,
    ) -> ZydraResult<u64> {
        if intent.component.is_none() {
            intent.component = Some(component.clone());
        }

        // FLAG_ACTIVITY_CLEAR_TASK tears down existing task activities first.
        if intent.has_flag(FLAG_ACTIVITY_CLEAR_TASK) {
            while !self.stack.is_empty() {
                let top_idx = self.stack.len() - 1;
                self.transition_record_at(top_idx, ActivityLifecycle::Destroyed)?;
                self.stack.pop();
            }
        }

        // FLAG_ACTIVITY_SINGLE_TOP reuses the top activity if its component matches.
        if intent.has_flag(FLAG_ACTIVITY_SINGLE_TOP) {
            if let Some(top) = self.stack.last_mut() {
                if top.component == component {
                    top.intent = intent;
                    let id = top.id;
                    let top_idx = self.stack.len() - 1;
                    self.transition_record_at(top_idx, ActivityLifecycle::Resumed)?;
                    return Ok(id);
                }
            }
        }

        // FLAG_ACTIVITY_CLEAR_TOP pops activities above an existing matching instance.
        if intent.has_flag(FLAG_ACTIVITY_CLEAR_TOP) {
            if let Some(existing_idx) = self.stack.iter().rposition(|r| r.component == component) {
                while self.stack.len() - 1 > existing_idx {
                    let top_idx = self.stack.len() - 1;
                    self.transition_record_at(top_idx, ActivityLifecycle::Destroyed)?;
                    self.stack.pop();
                }
                self.stack[existing_idx].intent = intent;
                let id = self.stack[existing_idx].id;
                self.transition_record_at(existing_idx, ActivityLifecycle::Resumed)?;
                return Ok(id);
            }
        }

        // Transition current top to Paused -> Stopped (or Destroyed if marked NO_HISTORY).
        if let Some(top_idx) = self.stack.len().checked_sub(1) {
            let no_history = self.stack[top_idx].no_history;
            if no_history {
                self.transition_record_at(top_idx, ActivityLifecycle::Destroyed)?;
                self.stack.pop();
            } else {
                self.transition_record_at(top_idx, ActivityLifecycle::Stopped)?;
            }
        }

        // Allocate and drive the new activity through Created -> Started -> Resumed.
        let id = self.next_id;
        self.next_id += 1;

        let no_history = intent.has_flag(FLAG_ACTIVITY_NO_HISTORY);
        let record = ActivityRecord {
            id,
            component: component.clone(),
            intent,
            state: ActivityLifecycle::Created,
            saved_instance_state: Bundle::new(),
            pinned_root,
            no_history,
            result_code: None,
            result_data: None,
        };
        self.stack.push(record);
        self.record_event(id, &component, None, ActivityLifecycle::Created);

        let new_idx = self.stack.len() - 1;
        self.transition_record_at(new_idx, ActivityLifecycle::Resumed)?;
        Ok(id)
    }

    /// Finish and remove the top activity (`Resumed -> Paused -> Stopped -> Destroyed`),
    /// resuming the next activity underneath if one exists.
    pub fn finish_top(&mut self) -> Option<ActivityRecord> {
        let top_idx = self.stack.len().checked_sub(1)?;
        let _ = self.transition_record_at(top_idx, ActivityLifecycle::Destroyed);
        let finished = self.stack.pop()?;

        if let Some(new_top_idx) = self.stack.len().checked_sub(1) {
            let _ = self.transition_record_at(new_top_idx, ActivityLifecycle::Resumed);
        }
        Some(finished)
    }

    /// Handle hardware/software Back press.
    ///
    /// Finishes the top activity and resumes the previous activity unless the stack is empty
    /// or the sole remaining activity is a pinned root (e.g. Mini-Launcher).
    /// Returns `true` if the back press navigated/closed an activity.
    pub fn on_back_pressed(&mut self) -> bool {
        match self.stack.len() {
            0 => false,
            1 if self.stack[0].pinned_root => false,
            _ => self.finish_top().is_some(),
        }
    }

    /// Pause the currently resumed activity (e.g., when a dialog or host window loses focus).
    pub fn pause_top(&mut self) -> ZydraResult<()> {
        if let Some(top_idx) = self.stack.len().checked_sub(1) {
            self.transition_record_at(top_idx, ActivityLifecycle::Paused)?;
        }
        Ok(())
    }

    /// Resume the top activity if it is currently Paused or Stopped.
    pub fn resume_top(&mut self) -> ZydraResult<()> {
        if let Some(top_idx) = self.stack.len().checked_sub(1) {
            self.transition_record_at(top_idx, ActivityLifecycle::Resumed)?;
        }
        Ok(())
    }

    /// Stop the top activity (e.g., instance moved to background).
    pub fn stop_top(&mut self) -> ZydraResult<()> {
        if let Some(top_idx) = self.stack.len().checked_sub(1) {
            self.transition_record_at(top_idx, ActivityLifecycle::Stopped)?;
        }
        Ok(())
    }

    /// Return the currently `Resumed` activity, if any.
    pub fn current_resumed(&self) -> Option<&ActivityRecord> {
        self.stack
            .last()
            .filter(|rec| rec.state == ActivityLifecycle::Resumed)
    }

    /// Return the top activity regardless of lifecycle state.
    pub fn top(&self) -> Option<&ActivityRecord> {
        self.stack.last()
    }

    /// Return mutable reference to the top activity (e.g., to save instance state).
    pub fn top_mut(&mut self) -> Option<&mut ActivityRecord> {
        self.stack.last_mut()
    }

    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    pub fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }

    pub fn records(&self) -> &[ActivityRecord] {
        &self.stack
    }

    pub fn lifecycle_log(&self) -> &[LifecycleEvent] {
        &self.lifecycle_log
    }

    pub fn clear_lifecycle_log(&mut self) {
        self.lifecycle_log.clear();
    }
}
