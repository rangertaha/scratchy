job "paenvironmentdigest.com" {
  domains    = ["paenvironmentdigest.com"]
  start_urls = ["http://paenvironmentdigest.com/"]

  rule {
    id            = "articles"
    allow         = ["NewsletterArticleID=\\d+"]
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
        kind  = "xpath"
        value = "//td[p[contains(.,\"[Posted:\")]]/ancestor::table[1]//tr[1]"
      }
    }

    prop "body" {
      type     = "list(string)"
      required = true
      selector {
        kind  = "xpath"
        value = "//td[p[contains(.,\"[Posted:\")]]/p"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind  = "css"
        value = "td > p"
        then {
          kind  = "regex"
          value = "\\[Posted: (\\w+ \\d+, \\d{4})\\]"
        }
        transform "date" {
          format = "%B %d, %Y"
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
