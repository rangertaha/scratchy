from django.db import models

# Create your models here.


class Domain(models.Model):
    proto = models.CharField(max_length=30)
    sub = models.CharField(max_length=30)
    domain = models.CharField(max_length=30)
    tld = models.CharField(max_length=30)

class URL(models.Model):
    uri = models.CharField(max_length=30)
# Domain/Uri/<ID>/


