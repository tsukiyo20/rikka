#!/bin/bash
set -eu
cd "$(dirname "$0")"
exec ./Start-Mac.command --sweep
