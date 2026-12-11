#lang racket

;; JSON/CSV report exports. Reports are fully rendered before the destination is
;; replaced, and temporary files live beside the destination for atomic rename.

(require json
         racket/file
         racket/list
         "traffic-store.rkt")

(provide export-traffic
         export-diagnostics)

(define csv-fields '(timestamp_ms rx_bps tx_bps rx_bytes tx_bytes))

(define (fail message . args)
  (raise-user-error 'reports (apply format message args)))

(define (atomic-write-text! path text)
  (make-directory* (path-only path))
  (call-with-atomic-output-file
   path
   (lambda (output temporary)
     (display text output))))

(define (csv-cell value)
  (define text (if (number? value) (number->string value) value))
  (if (regexp-match? #px"[,\"\r\n]" text)
      (string-append "\"" (regexp-replace* #px"\"" text "\"\"") "\"")
      text))

(define (samples->csv samples)
  (string-join
   (cons (string-join (map symbol->string csv-fields) ",")
         (for/list ([sample (in-list samples)])
           (string-join (map (lambda (field) (csv-cell (hash-ref sample field)))
                             csv-fields)
                        ",")))
   "\n"))

;; Diagnostic responses commonly use symbol-keyed hashes. Racket's JSON writer
;; encodes symbol keys as JSON object strings; convert recursively without mutation.
(define (json-value value)
  (cond
    [(or (null? value) (boolean? value) (string? value)
         (exact-integer? value) (and (inexact-real? value) (rational? value)))
     value]
    [(eq? value 'null) 'null]
    [(symbol? value) (symbol->string value)]
    [(path? value) (path->string value)]
    [(hash? value)
     (for/hash ([(key item) (in-hash value)])
       (unless (or (string? key) (symbol? key))
         (fail "diagnostic object keys must be strings or symbols"))
       ;; Racket's JSON writer encodes symbol keys as JSON object strings.
       (values (if (symbol? key) key (string->symbol key))
               (json-value item)))]
    [(list? value) (map json-value value)]
    [(vector? value) (map json-value (vector->list value))]
    [else (fail "diagnostics contain a non-JSON value: ~s" value)]))

(define (export-traffic path format span #:directory [directory #f])
  (unless (memq format '(csv json))
    (fail "format must be csv or json"))
  (define samples (traffic-samples span #:directory directory))
  (define summary (traffic-summary span #:directory directory))
  (define corruptions (traffic-corruptions #:directory directory))
  (unless (null? corruptions)
    (eprintf "WARNING: export omits ~a corrupted daily file(s); inspect traffic-corruptions\n"
             (length corruptions)))
  (define content
    (case format
      [(csv) (samples->csv samples)]
      [(json) (jsexpr->string (hasheq 'span (symbol->string span)
                                      'summary (json-value summary)
                                      'samples (json-value samples)
                                      'corruptions (json-value corruptions)))]))
  (atomic-write-text! path content))

(define (export-diagnostics path response)
  (define content (jsexpr->string (json-value response)))
  (atomic-write-text! path content))
