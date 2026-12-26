job "fillmoregazette.com" {
  title      = "Fillmore Gazette"
  domains    = ["fillmoregazette.com"]
  start_urls = ["http://fillmoregazette.com/"]

  rule {
    id            = "articles"
    allow         = ["^/[a-z-]+/[^/?]+(-[^/?-]+){2,}$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "links"
    content_types = ["html"]
  }

  rule {
    id = "profile"
    allow = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    follow        = false
    extractor     = "person"
  }

  extractor "article" {
    extends = "article"

    prop "title" {
      required = true
      selector {
        kind  = "css"
        value = "title"
        then {
          kind  = "regex"
          value = "^(.*?) \\|"
        }
      }
    }

    prop "body" {
      type     = "list(string)"
      required = true
      selector {
        kind  = "css"
        value = "div.scott_story_body p"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind  = "css"
        value = "div.submitted"
        then {
          kind  = "regex"
          value = "\\w+ \\d{1,2}(?:st|nd|rd|th)?, \\d{4}"
        }
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind  = "css"
        value = "div.submitted"
        then {
          kind  = "regex"
          value = "^By (.*?) —"
        }
      }
    }
  }

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }
}
