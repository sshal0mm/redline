import { useEffect, useState } from "react";

export function CheckProgress() {
  const [seconds, setSeconds] = useState(0);
  useEffect(() => {
    const start = performance.now();
    const timer = window.setInterval(() => {
      setSeconds(Math.floor((performance.now() - start) / 1000));
    }, 1000);
    return () => window.clearInterval(timer);
  }, []);
  return (
    <div className="inspector-help">
      <span role="status">
        {seconds < 10
          ? "Running read-only checks."
          : "Still waiting for live results. Nothing has been submitted."}
      </span>{" "}
      <span className="mono" role="timer">{seconds}s</span>
    </div>
  );
}
