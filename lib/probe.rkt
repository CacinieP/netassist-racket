#lang racket

(require json
         net/url)

(provide public-ip-probe
         geoip-probe
         ipv4-text?
         ipv6-text?)

(define (ipv4-text? value)
  (define parts (and (string? value) (string-split value ".")))
  (and (list? parts)
       (= (length parts) 4)
       (for/and ([part (in-list parts)])
         (define number (string->number part))
         (and (exact-integer? number) (<= 0 number 255)))))

(define (ipv6-text? value)
  (and (string? value) (regexp-match? #px"^[0-9A-Fa-f:]+$" value)
       (string-contains? value ":")))

(define (fetch-text url [timeout-ms 6000])
  (define custodian (make-custodian))
  (define result-channel (make-channel))
  (parameterize ([current-custodian custodian])
    (thread
     (lambda ()
       (with-handlers ([exn:fail?
                       (lambda (error)
                         (channel-put result-channel (cons #f (exn-message error))))])
         (define text
           (call/input-url (string->url url) get-pure-port
                           (lambda (port) (port->string port))))
         (channel-put result-channel (cons #t text))))))
  (define result (sync/timeout (/ timeout-ms 1000.0) result-channel))
  (custodian-shutdown-all custodian)
  (unless result (error 'fetch-text "request timed out: ~a" url))
  (unless (car result) (error 'fetch-text "~a: ~a" url (cdr result)))
  (cdr result))

(define (fetch-json url [timeout-ms 6000])
  (read-json (open-input-string (fetch-text url timeout-ms))))

(define (fetch-ip provider timeout-ms validator)
  (define value (string-trim (fetch-text provider timeout-ms)))
  (unless (validator value)
    (error 'fetch-ip "invalid IP response from ~a" provider))
  value)

(define (public-ip-probe [timeout-ms 6000])
  (define (safe-fetch provider validator)
    (with-handlers ([exn:fail? (lambda (error)
                               (values #f (exn-message error))) ])
      (values (fetch-ip provider timeout-ms validator) #f)))
  (define-values (ipv4 error4)
    (safe-fetch "https://api.ipify.org" ipv4-text?))
  (define-values (ipv6 error6)
    (safe-fetch "https://api6.ipify.org" ipv6-text?))
  (hasheq 'ipv4 ipv4 'ipv6 ipv6 'checked_at (current-milliseconds)
          'errors (hasheq 'ipv4 error4 'ipv6 error6)))

(define (geoip-probe ip [timeout-ms 6000])
  (unless (or (ipv4-text? ip) (ipv6-text? ip))
    (error 'geoip-probe "invalid IP address: ~a" ip))
  (define response (fetch-json (format "https://ipwho.is/~a" ip) timeout-ms))
  (hasheq 'ip ip
          'success (equal? (hash-ref response 'success #f) #t)
          'country (hash-ref response 'country #f)
          'region (hash-ref response 'region #f)
          'city (hash-ref response 'city #f)
          'organization (hash-ref response 'connection #f)))
