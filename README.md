# watchdog
A watchdog for process monitoring

## About

Sometimes we need to protect a process from crashes or freezes. A watchdog can be used for this.

## How does it work?

The first thing a process should do is start a watchdog with the custom parameters.

Then, in its main loop, send `hb` to the watchdog's stdin, or send `sd` to shutdown. If nothing is sent within a specified time, the watchdog will take action: `kill`, `term`, or `custom`. For more details, you can read the help.
```sh
watchdog --help
```

