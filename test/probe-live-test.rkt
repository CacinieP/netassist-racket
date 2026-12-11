#lang racket

(require (file "../lib/probe.rkt"))

;; Opt-in only: this test talks to public HTTPS services.
(define probe (public-ip-probe 8000))
(define ipv4 (hash-ref probe 'ipv4))
(define ipv6 (hash-ref probe 'ipv6))
(unless (or ipv4 ipv6)
  (error 'probe-live-test "public IP probe failed: ~s" (hash-ref probe 'errors)))
(when ipv4
  (define geo (geoip-probe ipv4 8000))
  (unless (hash-ref geo 'success)
    (error 'probe-live-test "GeoIP lookup failed for ~a" ipv4)))
(printf "Public IP probe passed (IPv4 ~a, IPv6 ~a).\n"
        (or ipv4 "unavailable") (or ipv6 "unavailable"))
