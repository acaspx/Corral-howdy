# Updates

Corral checks for updates when it starts and once a day after that, and asks before installing one.

- The main window's **Updates** section shows the version you have and when Corral last checked. When an update is out, it also shows what changed.
- **Update and restart** installs it. While an agent is working the button waits, and says how many agents are working. Corral never restarts in the middle of a task.
- **Check now** checks straight away.
- **Get beta updates** adds early versions. Turning it off doesn't take you back a version; you'll move to the next release when it's out.

Every update is checked against Corral's signing key before it's installed. If you installed with Homebrew, Corral still updates itself, so `brew upgrade` leaves it alone.
