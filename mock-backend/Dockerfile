FROM --platform=$BUILDPLATFORM python:3.14.10-slim@sha256:f57c4c23b985d95deea5bc5249e2f9c8a512b4cc9d5d3fd31900cbd2f5f0a604

WORKDIR /app

COPY server.py .

ENTRYPOINT ["python3", "server.py"]
