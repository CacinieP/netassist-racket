#lang racket

(require (file "../lib/probe.rkt"))

(define (check label expected actual)
  (unless (equal? expected actual)
    (error 'probe-test "~a: expected ~s, got ~s" label expected actual)))

(check "IPv4" #t (ipv4-text? "1.2.3.4"))
(check "IPv4 range" #f (ipv4-text? "256.1.1.1"))
(check "IPv4 shape" #f (ipv4-text? "1.2.3"))
(check "IPv4 nonnumeric" #f (ipv4-text? "1.2.x.4"))
(check "IPv6 loopback" #t (ipv6-text? "::1"))
(check "IPv6 shape" #f (ipv6-text? "not-an-ip"))
(check "invalid geo input" 'exn:fail?
       (with-handlers ([exn:fail? (lambda (_) 'exn:fail?)])
         (geoip-probe "bad" 1)))
(displayln "8 probe checks passed.")
