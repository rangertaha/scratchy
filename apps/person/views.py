from django.shortcuts import render

# Create your views here.
from django.conf.urls import url, include
from django.contrib.auth.models import User
from rest_framework import routers, serializers, viewsets

from .models import Person, Phone, Address, NationalID, Email, Username
from .serializers import PersonSerializer, PhoneSerializer, AddressSerializer, \
    NationalIDSerializer, EmailSerializer, UsernameSerializer


class PersonViewSet(viewsets.ModelViewSet):
    queryset = Person.objects.all()
    serializer_class = PersonSerializer


class PhoneViewSet(viewsets.ModelViewSet):
    queryset = Phone.objects.all()
    serializer_class = PhoneSerializer


class AddressViewSet(viewsets.ModelViewSet):
    queryset = Address.objects.all()
    serializer_class = AddressSerializer


class NationalIDViewSet(viewsets.ModelViewSet):
    queryset = NationalID.objects.all()
    serializer_class = NationalIDSerializer


class EmailViewSet(viewsets.ModelViewSet):
    queryset = Email.objects.all()
    serializer_class = EmailSerializer


class UsernameViewSet(viewsets.ModelViewSet):
    queryset = Username.objects.all()
    serializer_class = UsernameSerializer
