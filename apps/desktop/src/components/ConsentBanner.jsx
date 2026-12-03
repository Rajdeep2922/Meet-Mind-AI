import { IconShield } from "./Icons";

export function ConsentBanner({ acknowledged, onToggle }) {
  return (
    <div className="notice-box notice-info">
      <div className="notice-header">
        <IconShield />
        <strong>Local-First Recording & Participant Consent</strong>
      </div>
      <p className="notice-text">
        MeetMind captures audio locally on this Windows device only after explicit user action and
        never uploads recordings to the cloud. Before starting any meeting capture (Milestone 2+),
        ensure all participants are informed according to your local laws and organizational policy.
      </p>
      {typeof onToggle === "function" && (
        <label className="checkbox-row">
          <input
            type="checkbox"
            checked={Boolean(acknowledged)}
            onChange={(e) => onToggle(e.target.checked)}
          />
          <span>Require participant consent reminder before capture starts</span>
        </label>
      )}
    </div>
  );
}
